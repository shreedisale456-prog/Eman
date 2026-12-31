use anyhow::{Context, Result};
use eman_core::{CapturedFrame, MonitorRect, ScreenCapturer};
use eman_proto::MonitorInfo;
use std::time::Instant;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    DXGI_OUTDUPL_POINTER_SHAPE_INFO,
};

pub struct DxgiCapturer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    adapter: IDXGIAdapter,
    output1: IDXGIOutput1,
    duplication: Option<IDXGIOutputDuplication>,
    staging: Option<ID3D11Texture2D>,
    monitors: Vec<MonitorRect>,
    active_idx: u32,
    width: u32,
    height: u32,
    start_time: Instant,
    pointer_shape: Vec<u8>,
    pointer_info: DXGI_OUTDUPL_POINTER_SHAPE_INFO,
    has_pointer_shape: bool,
    last_pointer_x: i32,
    last_pointer_y: i32,
    last_pointer_vis: bool,
}

impl DxgiCapturer {
    pub fn new() -> Result<Self> {
        unsafe {
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            let feature_levels = [D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .context("D3D11CreateDevice failed")?;

            let device = device.context("D3D11 device missing")?;
            let context = context.context("D3D11 context missing")?;

            let dxgi_device: IDXGIDevice = device.cast()?;
            let adapter = dxgi_device.GetAdapter()?;
            let mut monitors = Vec::new();
            let mut idx = 0u32;
            while let Ok(out) = adapter.EnumOutputs(idx) {
                if let Ok(desc) = out.GetDesc() {
                    let rc = desc.DesktopCoordinates;
                    monitors.push(MonitorRect {
                        id: idx,
                        left: rc.left,
                        top: rc.top,
                        width: rc.right - rc.left,
                        height: rc.bottom - rc.top,
                        primary: idx == 0,
                    });
                }
                idx += 1;
            }
            if monitors.is_empty() {
                anyhow::bail!("No DXGI outputs found");
            }

            let output = adapter.EnumOutputs(0).context("No primary DXGI output")?;
            let width = monitors[0].width as u32;
            let height = monitors[0].height as u32;

            let output1: IDXGIOutput1 = output.cast()?;
            let duplication = output1
                .DuplicateOutput(&device)
                .context("IDXGIOutput1::DuplicateOutput failed")?;

            Ok(Self {
                device,
                context,
                adapter,
                output1,
                duplication: Some(duplication),
                staging: None,
                monitors,
                active_idx: 0,
                width,
                height,
                start_time: Instant::now(),
                pointer_shape: Vec::new(),
                pointer_info: DXGI_OUTDUPL_POINTER_SHAPE_INFO::default(),
                has_pointer_shape: false,
                last_pointer_x: -1,
                last_pointer_y: -1,
                last_pointer_vis: false,
            })
        }
    }

    fn reinit_duplication(&mut self) -> Result<()> {
        unsafe {
            self.duplication = None;
            self.duplication = Some(
                self.output1
                    .DuplicateOutput(&self.device)
                    .context("DuplicateOutput re-init failed")?,
            );
            self.staging = None;
            Ok(())
        }
    }

    fn ensure_staging(&mut self, desc: &D3D11_TEXTURE2D_DESC) -> Result<ID3D11Texture2D> {
        if let Some(ref st) = self.staging {
            let mut st_desc = D3D11_TEXTURE2D_DESC::default();
            unsafe { st.GetDesc(&mut st_desc) };
            if st_desc.Width == desc.Width && st_desc.Height == desc.Height {
                return Ok(st.clone());
            }
        }
        let mut st_desc = *desc;
        st_desc.Width = desc.Width;
        st_desc.Height = desc.Height;
        st_desc.MipLevels = 1;
        st_desc.ArraySize = 1;
        st_desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        st_desc.SampleDesc.Count = 1;
        st_desc.Usage = D3D11_USAGE_STAGING;
        st_desc.BindFlags = 0;
        st_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        st_desc.MiscFlags = 0;

        let mut tex: Option<ID3D11Texture2D> = None;
        unsafe {
            self.device
                .CreateTexture2D(&st_desc, None, Some(&mut tex))
                .context("CreateTexture2D staging failed")?;
        }
        let tex = tex.context("Staging texture missing")?;
        self.staging = Some(tex.clone());
        Ok(tex)
    }

    fn overlay_cursor(&self, bgra: &mut [u8], pos_x: i32, pos_y: i32) {
        if !self.has_pointer_shape || self.pointer_shape.is_empty() {
            return;
        }
        let pw = self.pointer_info.Width as i32;
        let ph = self.pointer_info.Height as i32;
        let pitch = self.pointer_info.Pitch as usize;
        let shape_type = self.pointer_info.Type;
        let frame_w = self.width as i32;
        let frame_h = self.height as i32;
        let frame_stride = (self.width * 4) as usize;

        // DXGI_OUTDUPL_POINTER_SHAPE_TYPE: 1=MONOCHROME, 2=COLOR, 4=MASKED_COLOR
        match shape_type {
            2 => {
                // ARGB/BGRA 32-bit alpha blended cursor
                for y in 0..ph {
                    let dy = pos_y + y;
                    if dy < 0 || dy >= frame_h {
                        continue;
                    }
                    for x in 0..pw {
                        let dx = pos_x + x;
                        if dx < 0 || dx >= frame_w {
                            continue;
                        }
                        let src_idx = (y as usize) * pitch + (x as usize) * 4;
                        if src_idx + 3 >= self.pointer_shape.len() {
                            continue;
                        }
                        let sb = self.pointer_shape[src_idx] as u32;
                        let sg = self.pointer_shape[src_idx + 1] as u32;
                        let sr = self.pointer_shape[src_idx + 2] as u32;
                        let sa = self.pointer_shape[src_idx + 3] as u32;
                        if sa == 0 {
                            continue;
                        }
                        let dst_idx = (dy as usize) * frame_stride + (dx as usize) * 4;
                        if sa == 255 {
                            bgra[dst_idx] = sb as u8;
                            bgra[dst_idx + 1] = sg as u8;
                            bgra[dst_idx + 2] = sr as u8;
                        } else {
                            let inv_a = 255 - sa;
                            bgra[dst_idx] = ((sb * sa + bgra[dst_idx] as u32 * inv_a) / 255) as u8;
                            bgra[dst_idx + 1] =
                                ((sg * sa + bgra[dst_idx + 1] as u32 * inv_a) / 255) as u8;
                            bgra[dst_idx + 2] =
                                ((sr * sa + bgra[dst_idx + 2] as u32 * inv_a) / 255) as u8;
                        }
                    }
                }
            }
            1 => {
                // Monochrome cursor (top half AND mask, bottom half XOR mask)
                let real_h = ph / 2;
                for y in 0..real_h {
                    let dy = pos_y + y;
                    if dy < 0 || dy >= frame_h {
                        continue;
                    }
                    for x in 0..pw {
                        let dx = pos_x + x;
                        if dx < 0 || dx >= frame_w {
                            continue;
                        }
                        let byte_idx = (x / 8) as usize;
                        let bit_mask = 0x80u8 >> (x % 8);
                        let and_idx = (y as usize) * pitch + byte_idx;
                        let xor_idx = ((y + real_h) as usize) * pitch + byte_idx;
                        if xor_idx >= self.pointer_shape.len() {
                            continue;
                        }
                        let and_bit = (self.pointer_shape[and_idx] & bit_mask) != 0;
                        let xor_bit = (self.pointer_shape[xor_idx] & bit_mask) != 0;
                        let dst_idx = (dy as usize) * frame_stride + (dx as usize) * 4;
                        if !and_bit && !xor_bit {
                            bgra[dst_idx] = 0;
                            bgra[dst_idx + 1] = 0;
                            bgra[dst_idx + 2] = 0;
                        } else if !and_bit && xor_bit {
                            bgra[dst_idx] = 255;
                            bgra[dst_idx + 1] = 255;
                            bgra[dst_idx + 2] = 255;
                        } else if and_bit && xor_bit {
                            bgra[dst_idx] ^= 0xFF;
                            bgra[dst_idx + 1] ^= 0xFF;
                            bgra[dst_idx + 2] ^= 0xFF;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

unsafe impl Send for DxgiCapturer {}

impl ScreenCapturer for DxgiCapturer {
    fn primary_monitor(&self) -> Result<MonitorInfo> {
        let m = &self.monitors[self.active_idx as usize];
        Ok(MonitorInfo {
            id: m.id,
            width: m.width as u32,
            height: m.height as u32,
            primary: m.primary,
        })
    }

    fn monitors(&self) -> Result<Vec<MonitorInfo>> {
        Ok(self
            .monitors
            .iter()
            .map(|m| MonitorInfo {
                id: m.id,
                width: m.width as u32,
                height: m.height as u32,
                primary: m.primary,
            })
            .collect())
    }

    fn active_monitor_rect(&self) -> Result<MonitorRect> {
        Ok(self.monitors[self.active_idx as usize])
    }

    fn switch_monitor(&mut self, monitor_id: u32) -> Result<bool> {
        if (monitor_id as usize) >= self.monitors.len() {
            return Ok(false);
        }
        unsafe {
            self.duplication = None;
            let output = self.adapter.EnumOutputs(monitor_id)?;
            let output1: IDXGIOutput1 = output.cast()?;
            let dup = output1.DuplicateOutput(&self.device)?;
            self.output1 = output1;
            self.duplication = Some(dup);
            self.staging = None;
            self.active_idx = monitor_id;
            let m = self.monitors[monitor_id as usize];
            self.width = m.width as u32;
            self.height = m.height as u32;
            Ok(true)
        }
    }

    fn capture_frame(&mut self, timeout_ms: u32) -> Result<Option<CapturedFrame>> {
        unsafe {
            let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;

            let dup = match self.duplication.as_ref() {
                Some(d) => d.clone(),
                None => {
                    self.reinit_duplication()?;
                    return Ok(None);
                }
            };
            let hr = dup.AcquireNextFrame(timeout_ms, &mut frame_info, &mut resource);
            if let Err(e) = hr {
                if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                    return Ok(None);
                }
                if e.code() == DXGI_ERROR_ACCESS_LOST {
                    tracing::warn!("DXGI_ERROR_ACCESS_LOST: re-initializing desktop duplication");
                    let _ = self.reinit_duplication();
                    return Ok(None);
                }
                return Err(e.into());
            }

            // Update pointer shape if changed
            if frame_info.PointerShapeBufferSize > 0 {
                let mut buf = vec![0u8; frame_info.PointerShapeBufferSize as usize];
                let mut req_size = 0u32;
                let mut pinfo = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
                if dup
                    .GetFramePointerShape(
                        buf.len() as u32,
                        buf.as_mut_ptr() as *mut _,
                        &mut req_size,
                        &mut pinfo,
                    )
                    .is_ok()
                {
                    self.pointer_shape = buf;
                    self.pointer_info = pinfo;
                    self.has_pointer_shape = true;
                }
            }

            let ptr_x = frame_info.PointerPosition.Position.x;
            let ptr_y = frame_info.PointerPosition.Position.y;
            let ptr_vis = frame_info.PointerPosition.Visible.as_bool();
            let pointer_moved = frame_info.LastMouseUpdateTime != 0
                || ptr_x != self.last_pointer_x
                || ptr_y != self.last_pointer_y
                || ptr_vis != self.last_pointer_vis;
            self.last_pointer_x = ptr_x;
            self.last_pointer_y = ptr_y;
            self.last_pointer_vis = ptr_vis;

            let has_dirty_rects = frame_info.TotalMetadataBufferSize > 0
                || (frame_info.AccumulatedFrames > 0 && frame_info.LastPresentTime != 0)
                || pointer_moved;

            let resource = match resource {
                Some(r) => r,
                None => {
                    let _ = dup.ReleaseFrame();
                    return Ok(None);
                }
            };

            let tex: ID3D11Texture2D = resource.cast()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            let staging = self.ensure_staging(&desc)?;

            self.context.CopyResource(&staging, &tex);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;

            let w = desc.Width;
            let h = desc.Height;
            self.width = w;
            self.height = h;
            let dst_stride = (w * 4) as usize;
            let src_stride = mapped.RowPitch as usize;
            let mut bgra_data = vec![0u8; dst_stride * h as usize];

            let src_ptr = mapped.pData as *const u8;
            for row in 0..h as usize {
                let src_row = std::slice::from_raw_parts(src_ptr.add(row * src_stride), dst_stride);
                let dst_row = &mut bgra_data[row * dst_stride..(row + 1) * dst_stride];
                dst_row.copy_from_slice(src_row);
            }

            self.context.Unmap(&staging, 0);
            let _ = dup.ReleaseFrame();

            if frame_info.PointerPosition.Visible.as_bool() {
                self.overlay_cursor(
                    &mut bgra_data,
                    frame_info.PointerPosition.Position.x,
                    frame_info.PointerPosition.Position.y,
                );
            }

            Ok(Some(CapturedFrame {
                width: w,
                height: h,
                stride: w * 4,
                timestamp_us: self.start_time.elapsed().as_micros() as u64,
                has_dirty_rects,
                bgra_data,
            }))
        }
    }
}
