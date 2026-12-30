use anyhow::{bail, Context, Result};
use eman_core::{CapturedFrame, EncodedPacket, EncoderConfig, VideoEncoder};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{Interface, PWSTR, VARIANT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    ID3D11VideoContext, ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorInputView, ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL,
};
use windows::Win32::Media::MediaFoundation::{
    eAVEncCommonRateControlMode_CBR, eAVEncH264VProfile_Main, ICodecAPI, IMFActivate,
    IMFMediaBuffer, IMFMediaEventGenerator, IMFSample, IMFTransform, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFStartup, MFTEnumEx, MFVideoFormat_H264,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive, CODECAPI_AVEncCommonMeanBitRate,
    CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVDefaultBPictureCount,
    CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVLowLatencyMode, METransformHaveOutput,
    METransformNeedInput, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_ASYNCMFT,
    MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER, MFT_FRIENDLY_NAME_Attribute,
    MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_INFO, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO,
    MF_EVENT_FLAG_NO_WAIT, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_SUBTYPE,
    MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION, MFMediaType_Video, MFSTARTUP_FULL,
};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

struct GpuColorConverter {
    context: ID3D11DeviceContext,
    video_ctx: ID3D11VideoContext,
    processor: ID3D11VideoProcessor,
    in_tex: ID3D11Texture2D,
    out_tex: ID3D11Texture2D,
    staging_nv12: ID3D11Texture2D,
    in_view: ID3D11VideoProcessorInputView,
    out_view: ID3D11VideoProcessorOutputView,
    src_w: u32,
    dst_w: u32,
    dst_h: u32,
}

impl GpuColorConverter {
    fn new(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Result<Self> {
        unsafe {
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            let feature_levels = [D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .context("D3D11 video device creation failed")?;

            let device = device.context("Missing D3D11 device")?;
            let context = context.context("Missing D3D11 context")?;
            let video_dev: ID3D11VideoDevice = device.cast()?;
            let video_ctx: ID3D11VideoContext = context.cast()?;

            let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: DXGI_RATIONAL {
                    Numerator: 60,
                    Denominator: 1,
                },
                InputWidth: src_w,
                InputHeight: src_h,
                OutputFrameRate: DXGI_RATIONAL {
                    Numerator: 60,
                    Denominator: 1,
                },
                OutputWidth: dst_w,
                OutputHeight: dst_h,
                Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            };

            let vp_enum: ID3D11VideoProcessorEnumerator = video_dev
                .CreateVideoProcessorEnumerator(&content_desc)
                .context("CreateVideoProcessorEnumerator failed")?;
            let processor: ID3D11VideoProcessor = video_dev
                .CreateVideoProcessor(&vp_enum, 0)
                .context("CreateVideoProcessor failed")?;

            let mut in_desc = D3D11_TEXTURE2D_DESC::default();
            in_desc.Width = src_w;
            in_desc.Height = src_h;
            in_desc.MipLevels = 1;
            in_desc.ArraySize = 1;
            in_desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
            in_desc.SampleDesc.Count = 1;
            in_desc.Usage = D3D11_USAGE_DEFAULT;
            in_desc.CPUAccessFlags = 0;
            in_desc.BindFlags = 0;
            let mut in_tex: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&in_desc, None, Some(&mut in_tex))
                .context("CreateTexture2D in_tex failed")?;
            let in_tex = in_tex.context("in_tex missing")?;

            let mut out_desc = D3D11_TEXTURE2D_DESC::default();
            out_desc.Width = dst_w;
            out_desc.Height = dst_h;
            out_desc.MipLevels = 1;
            out_desc.ArraySize = 1;
            out_desc.Format = DXGI_FORMAT_NV12;
            out_desc.SampleDesc.Count = 1;
            out_desc.Usage = D3D11_USAGE_DEFAULT;
            out_desc.BindFlags = D3D11_BIND_RENDER_TARGET.0 as u32;
            let mut out_tex: Option<ID3D11Texture2D> = None;
            device.CreateTexture2D(&out_desc, None, Some(&mut out_tex))?;
            let out_tex = out_tex.context("out_tex missing")?;

            let mut st_desc = out_desc;
            st_desc.Usage = D3D11_USAGE_STAGING;
            st_desc.BindFlags = 0;
            st_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging_nv12: Option<ID3D11Texture2D> = None;
            device.CreateTexture2D(&st_desc, None, Some(&mut staging_nv12))?;
            let staging_nv12 = staging_nv12.context("staging_nv12 missing")?;

            let in_view_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: Default::default(),
            };
            let mut in_view: Option<ID3D11VideoProcessorInputView> = None;
            video_dev
                .CreateVideoProcessorInputView(&in_tex, &vp_enum, &in_view_desc, Some(&mut in_view))
                .context("CreateVideoProcessorInputView failed")?;
            let in_view = in_view.context("in_view missing")?;

            let out_view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: Default::default(),
            };
            let mut out_view: Option<ID3D11VideoProcessorOutputView> = None;
            video_dev
                .CreateVideoProcessorOutputView(&out_tex, &vp_enum, &out_view_desc, Some(&mut out_view))
                .context("CreateVideoProcessorOutputView failed")?;
            let out_view = out_view.context("out_view missing")?;

            Ok(Self {
                context,
                video_ctx,
                processor,
                in_tex,
                out_tex,
                staging_nv12,
                in_view,
                out_view,
                src_w,
                dst_w,
                dst_h,
            })
        }
    }

    fn convert_bgra_to_nv12(&self, bgra: &[u8], out_nv12: &mut [u8]) -> Result<()> {
        unsafe {
            let src_stride = self.src_w * 4;
            self.context.UpdateSubresource(
                &self.in_tex,
                0,
                None,
                bgra.as_ptr() as *const c_void,
                src_stride,
                0,
            );

            let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: std::mem::ManuallyDrop::new(Some(self.in_view.clone())),
                ..Default::default()
            }];
            let blt_res = self.video_ctx
                .VideoProcessorBlt(&self.processor, &self.out_view, 0, &streams);
            std::mem::ManuallyDrop::drop(&mut streams[0].pInputSurface);
            blt_res.context("VideoProcessorBlt failed")?;

            self.context.CopyResource(&self.staging_nv12, &self.out_tex);

            let mut mapped_out = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&self.staging_nv12, 0, D3D11_MAP_READ, 0, Some(&mut mapped_out))?;
            let out_ptr = mapped_out.pData as *const u8;
            let pitch = mapped_out.RowPitch as usize;
            let w = self.dst_w as usize;
            let h = self.dst_h as usize;

            // Copy Y plane (h rows) + UV plane (h/2 rows)
            for row in 0..h {
                let s = std::slice::from_raw_parts(out_ptr.add(row * pitch), w);
                out_nv12[row * w..(row + 1) * w].copy_from_slice(s);
            }
            let uv_offset_src = h * pitch;
            let uv_offset_dst = h * w;
            for row in 0..(h / 2) {
                let s = std::slice::from_raw_parts(out_ptr.add(uv_offset_src + row * pitch), w);
                out_nv12[uv_offset_dst + row * w..uv_offset_dst + (row + 1) * w].copy_from_slice(s);
            }
            self.context.Unmap(&self.staging_nv12, 0);
            Ok(())
        }
    }
}

pub struct MfH264Encoder {
    name: String,
    cfg: EncoderConfig,
    transform: IMFTransform,
    events: IMFMediaEventGenerator,
    codec_api: Option<ICodecAPI>,
    provides_samples: bool,
    out_buf_size: u32,
    need_input_count: u32,
    gpu_conv: GpuColorConverter,
    nv12_buf: Vec<u8>,
    cached_sps: Option<Vec<u8>>,
    cached_pps: Option<Vec<u8>>,
    pending_timestamps: VecDeque<u64>,
    force_next_idr: AtomicBool,
}

impl MfH264Encoder {
    pub fn new(cfg: EncoderConfig, src_w: u32, src_h: u32) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).context("MFStartup failed")?;

            let in_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_NV12,
            };
            let out_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_H264,
            };

            let mut activates_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0u32;
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
                Some(&in_info),
                Some(&out_info),
                &mut activates_ptr,
                &mut count,
            )
            .context("MFTEnumEx failed")?;

            if count == 0 || activates_ptr.is_null() {
                bail!("No hardware MediaFoundation H.264 Async MFT found");
            }

            let activates = std::slice::from_raw_parts(activates_ptr, count as usize);
            let activate = activates[0]
                .as_ref()
                .context("First MFT activate is null")?
                .clone();

            let mut name = String::from("Hardware H.264 MFT");
            let mut name_ptr = PWSTR::null();
            let mut name_len = 0u32;
            if activate
                .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut name_ptr, &mut name_len)
                .is_ok()
                && !name_ptr.is_null()
            {
                name = name_ptr.to_string().unwrap_or(name);
                CoTaskMemFree(Some(name_ptr.as_ptr() as *const c_void));
            }

            let transform: IMFTransform = activate
                .ActivateObject()
                .context("ActivateObject<IMFTransform> failed")?;
            for act in activates {
                drop(act.clone());
            }
            CoTaskMemFree(Some(activates_ptr as *const c_void));

            // Mandatory Async MFT Unlock
            let attrs = transform.GetAttributes()?;
            attrs
                .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                .context("MF_TRANSFORM_ASYNC_UNLOCK failed")?;

            // Configure ICodecAPI low-latency settings
            let codec_api: Option<ICodecAPI> = transform.cast().ok();
            if let Some(ref api) = codec_api {
                let v_bool = VARIANT::from(true);
                let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &v_bool);

                let v_bframes = VARIANT::from(0u32);
                let _ = api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &v_bframes);

                let v_rc = VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32);
                let _ = api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &v_rc);

                let v_br = VARIANT::from(cfg.bitrate_bps);
                let _ = api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &v_br);
            }

            let frame_size = ((cfg.width as u64) << 32) | (cfg.height as u64);
            let frame_rate = ((cfg.fps as u64) << 32) | 1u64;

            // Output media type (H.264) MUST be set before input type
            let out_mt = MFCreateMediaType()?;
            out_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out_mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            out_mt.SetUINT32(&MF_MT_AVG_BITRATE, cfg.bitrate_bps)?;
            out_mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out_mt.SetUINT64(&MF_MT_FRAME_SIZE, frame_size)?;
            out_mt.SetUINT64(&MF_MT_FRAME_RATE, frame_rate)?;
            out_mt.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32)?;
            transform
                .SetOutputType(0, &out_mt, 0)
                .context("SetOutputType(H264) failed")?;

            // Input media type (NV12)
            let in_mt = MFCreateMediaType()?;
            in_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            in_mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            in_mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            in_mt.SetUINT64(&MF_MT_FRAME_SIZE, frame_size)?;
            in_mt.SetUINT64(&MF_MT_FRAME_RATE, frame_rate)?;
            transform
                .SetInputType(0, &in_mt, 0)
                .context("SetInputType(NV12) failed")?;

            let out_stream_info: MFT_OUTPUT_STREAM_INFO = transform.GetOutputStreamInfo(0)?;
            let provides_samples =
                (out_stream_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
            let out_buf_size = out_stream_info.cbSize.max(512 * 1024);

            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

            let events: IMFMediaEventGenerator = transform
                .cast()
                .context("MFT does not implement IMFMediaEventGenerator")?;

            let gpu_conv = GpuColorConverter::new(src_w, src_h, cfg.width, cfg.height)?;
            let nv12_len = (cfg.width as usize * cfg.height as usize * 3) / 2;

            Ok(Self {
                name,
                cfg,
                transform,
                events,
                codec_api,
                provides_samples,
                out_buf_size,
                need_input_count: 0,
                gpu_conv,
                nv12_buf: vec![0u8; nv12_len],
                cached_sps: None,
                cached_pps: None,
                pending_timestamps: VecDeque::new(),
                force_next_idr: AtomicBool::new(true),
            })
        }
    }

    fn drain_events_and_outputs(
        &mut self,
        wait_for_input: bool,
        out_packets: &mut Vec<EncodedPacket>,
    ) -> Result<()> {
        unsafe {
            let start = std::time::Instant::now();
            loop {
                let ev = match self.events.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                    Ok(ev) => ev,
                    Err(_) => {
                        if wait_for_input && self.need_input_count == 0 {
                            if start.elapsed() > std::time::Duration::from_millis(500) {
                                bail!("MFT timed out waiting for METransformNeedInput");
                            }
                            std::thread::sleep(std::time::Duration::from_millis(1));
                            continue;
                        }
                        break;
                    }
                };
                let ev_type = ev.GetType()?;
                if ev_type == METransformNeedInput.0 as u32 {
                    self.need_input_count += 1;
                    if wait_for_input {
                        break;
                    }
                } else if ev_type == METransformHaveOutput.0 as u32 {
                    self.pull_output(out_packets)?;
                }
            }
            Ok(())
        }
    }

    fn pull_output(&mut self, out_packets: &mut Vec<EncodedPacket>) -> Result<()> {
        unsafe {
            let mut out_buf = MFT_OUTPUT_DATA_BUFFER::default();
            if !self.provides_samples {
                let sample: IMFSample = MFCreateSample()?;
                let mem: IMFMediaBuffer = MFCreateMemoryBuffer(self.out_buf_size)?;
                sample.AddBuffer(&mem)?;
                out_buf.pSample = std::mem::ManuallyDrop::new(Some(sample));
            }

            let mut status = 0u32;
            let mut bufs = [out_buf];
            let res = self.transform.ProcessOutput(0, &mut bufs, &mut status);
            let sample_opt = std::mem::ManuallyDrop::take(&mut bufs[0].pSample);
            if let Err(e) = res {
                drop(sample_opt);
                // MF_E_TRANSFORM_STREAM_CHANGE = 0xC00D6D61
                if e.code().0 == 0xC00D6D61u32 as i32 {
                    if let Ok(new_mt) = self.transform.GetOutputAvailableType(0, 0) {
                        let _ = self.transform.SetOutputType(0, &new_mt, 0);
                    }
                }
                return Ok(());
            }

            if let Some(sample) = sample_opt {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut ptr: *mut u8 = std::ptr::null_mut();
                let mut cur_len = 0u32;
                buffer.Lock(&mut ptr, None, Some(&mut cur_len))?;
                let raw = std::slice::from_raw_parts(ptr, cur_len as usize).to_vec();
                buffer.Unlock()?;

                let ts = self.pending_timestamps.pop_front().unwrap_or(0);
                let (is_idr, fixed_nals) = self.normalize_annex_b(&raw);
                out_packets.push(EncodedPacket {
                    timestamp_us: ts,
                    is_keyframe: is_idr,
                    annex_b_data: fixed_nals,
                });
            }
            Ok(())
        }
    }

    /// Scans Annex-B NAL units, caches SPS (7) & PPS (8), and ensures every
    /// IDR (5) frame has SPS + PPS immediately preceding it.
    fn normalize_annex_b(&mut self, data: &[u8]) -> (bool, Vec<u8>) {
        let mut has_sps = false;
        let mut has_pps = false;
        let mut has_idr = false;

        let mut i = 0;
        while i + 4 < data.len() {
            let sc_len = if data[i..].starts_with(&[0, 0, 0, 1]) {
                4
            } else if data[i..].starts_with(&[0, 0, 1]) {
                3
            } else {
                i += 1;
                continue;
            };
            let nal_start = i + sc_len;
            let nal_type = data[nal_start] & 0x1F;
            let mut next = nal_start;
            while next + 3 < data.len() {
                if data[next..].starts_with(&[0, 0, 0, 1]) || data[next..].starts_with(&[0, 0, 1])
                {
                    break;
                }
                next += 1;
            }
            if next + 3 >= data.len() {
                next = data.len();
            }
            let nal_with_sc = &data[i..next];
            match nal_type {
                7 => {
                    has_sps = true;
                    let mut v = Vec::with_capacity(4 + (next - nal_start));
                    v.extend_from_slice(&[0, 0, 0, 1]);
                    v.extend_from_slice(&data[nal_start..next]);
                    self.cached_sps = Some(v);
                }
                8 => {
                    has_pps = true;
                    let mut v = Vec::with_capacity(4 + (next - nal_start));
                    v.extend_from_slice(&[0, 0, 0, 1]);
                    v.extend_from_slice(&data[nal_start..next]);
                    self.cached_pps = Some(v);
                }
                5 => {
                    has_idr = true;
                }
                _ => {}
            }
            let _ = nal_with_sc;
            i = next;
        }

        if has_idr && (!has_sps || !has_pps) {
            if let (Some(sps), Some(pps)) = (&self.cached_sps, &self.cached_pps) {
                let mut out = Vec::with_capacity(sps.len() + pps.len() + data.len());
                if !has_sps {
                    out.extend_from_slice(sps);
                }
                if !has_pps {
                    out.extend_from_slice(pps);
                }
                out.extend_from_slice(data);
                return (true, out);
            }
        }
        (has_idr, data.to_vec())
    }
}

unsafe impl Send for MfH264Encoder {}

impl VideoEncoder for MfH264Encoder {
    fn encoder_name(&self) -> &str {
        &self.name
    }

    fn output_resolution(&self) -> (u32, u32) {
        (self.cfg.width, self.cfg.height)
    }

    fn force_keyframe(&mut self) -> Result<()> {
        self.force_next_idr.store(true, Ordering::SeqCst);
        if let Some(ref api) = self.codec_api {
            unsafe {
                let v = VARIANT::from(1u32);
                let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &v);
            }
        }
        Ok(())
    }

    fn encode(&mut self, frame: &CapturedFrame) -> Result<Vec<EncodedPacket>> {
        let mut out_packets = Vec::new();
        self.gpu_conv
            .convert_bgra_to_nv12(&frame.bgra_data, &mut self.nv12_buf)?;

        if self.force_next_idr.swap(false, Ordering::SeqCst) {
            if let Some(ref api) = self.codec_api {
                unsafe {
                    let v = VARIANT::from(1u32);
                    let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &v);
                }
            }
        }

        if self.need_input_count == 0 {
            self.drain_events_and_outputs(true, &mut out_packets)?;
        }

        unsafe {
            let sample: IMFSample = MFCreateSample()?;
            let buf: IMFMediaBuffer = MFCreateMemoryBuffer(self.nv12_buf.len() as u32)?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            buf.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(self.nv12_buf.as_ptr(), ptr, self.nv12_buf.len());
            buf.Unlock()?;
            buf.SetCurrentLength(self.nv12_buf.len() as u32)?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime((frame.timestamp_us * 10) as i64)?;
            let dur = (10_000_000i64) / (self.cfg.fps as i64);
            sample.SetSampleDuration(dur)?;

            self.transform
                .ProcessInput(0, &sample, 0)
                .context("MFT ProcessInput failed")?;
            self.need_input_count = self.need_input_count.saturating_sub(1);
            self.pending_timestamps.push_back(frame.timestamp_us);
        }

        self.drain_events_and_outputs(false, &mut out_packets)?;
        Ok(out_packets)
    }
}
