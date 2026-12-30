#import <Foundation/Foundation.h>
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreVideo/CoreVideo.h>
#import <CoreMedia/CoreMedia.h>
#import <VideoToolbox/VideoToolbox.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <CoreImage/CoreImage.h>
#import <ApplicationServices/ApplicationServices.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>

typedef struct {
    uint32_t display_id;
    int32_t left;
    int32_t top;
    int32_t width;
    int32_t height;
    uint8_t primary;
} EmanMacDisplay;

int32_t eman_mac_get_displays(EmanMacDisplay *out_list, int32_t max_count) {
    uint32_t count = 0;
    CGDirectDisplayID ids[16];
    if (CGGetActiveDisplayList(16, ids, &count) != kCGErrorSuccess) {
        return 0;
    }
    CGDirectDisplayID main_id = CGMainDisplayID();
    int32_t n = (int32_t)count;
    if (n > max_count) n = max_count;
    for (int32_t i = 0; i < n; i++) {
        CGRect b = CGDisplayBounds(ids[i]);
        out_list[i].display_id = ids[i];
        out_list[i].left = (int32_t)b.origin.x;
        out_list[i].top = (int32_t)b.origin.y;
        out_list[i].width = (int32_t)b.size.width;
        out_list[i].height = (int32_t)b.size.height;
        out_list[i].primary = (ids[i] == main_id) ? 1 : 0;
    }
    return n;
}

void eman_mac_check_permissions(uint8_t *out_screen, uint8_t *out_ax) {
    *out_screen = CGPreflightScreenCaptureAccess() ? 1 : 0;
    *out_ax = AXIsProcessTrusted() ? 1 : 0;
}

// --- VideoToolbox H.264 Hardware Encoder ---
typedef void (*EmanVtPacketCallback)(
    void *user_ctx,
    uint64_t timestamp_us,
    uint8_t is_keyframe,
    const uint8_t *sps, size_t sps_len,
    const uint8_t *pps, size_t pps_len,
    const uint8_t *avcc_data, size_t avcc_len
);

typedef struct {
    VTCompressionSessionRef session;
    EmanVtPacketCallback cb;
    void *user_ctx;
    int32_t width;
    int32_t height;
    bool force_keyframe;
} EmanVtEncoder;

static void vt_output_callback(
    void *outputCallbackRefCon,
    void *sourceFrameRefCon,
    OSStatus status,
    VTEncodeInfoFlags infoFlags,
    CMSampleBufferRef sampleBuffer
) {
    (void)sourceFrameRefCon;
    (void)infoFlags;
    if (status != noErr || !sampleBuffer || !CMSampleBufferDataIsReady(sampleBuffer)) {
        return;
    }
    EmanVtEncoder *enc = (EmanVtEncoder *)outputCallbackRefCon;
    bool is_keyframe = false;
    CFArrayRef attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, false);
    if (attachments && CFArrayGetCount(attachments) > 0) {
        CFDictionaryRef dict = (CFDictionaryRef)CFArrayGetValueAtIndex(attachments, 0);
        is_keyframe = !CFDictionaryContainsKey(dict, kCMSampleAttachmentKey_NotSync);
    }

    const uint8_t *sps_ptr = NULL;
    size_t sps_len = 0;
    const uint8_t *pps_ptr = NULL;
    size_t pps_len = 0;
    if (is_keyframe) {
        CMFormatDescriptionRef fmt = CMSampleBufferGetFormatDescription(sampleBuffer);
        if (fmt) {
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fmt, 0, &sps_ptr, &sps_len, NULL, NULL);
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fmt, 1, &pps_ptr, &pps_len, NULL, NULL);
        }
    }

    CMBlockBufferRef block = CMSampleBufferGetDataBuffer(sampleBuffer);
    if (!block) return;
    size_t total_len = 0;
    char *data_ptr = NULL;
    if (CMBlockBufferGetDataPointer(block, 0, NULL, &total_len, &data_ptr) != kCMBlockBufferNoErr) {
        return;
    }
    CMTime pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer);
    uint64_t ts_us = (uint64_t)(CMTimeGetSeconds(pts) * 1000000.0);
    enc->cb(
        enc->user_ctx,
        ts_us,
        is_keyframe ? 1 : 0,
        sps_ptr, sps_len,
        pps_ptr, pps_len,
        (const uint8_t *)data_ptr, total_len
    );
}

void *eman_mac_vt_create(
    int32_t width,
    int32_t height,
    int32_t bitrate_bps,
    int32_t fps,
    EmanVtPacketCallback cb,
    void *user_ctx,
    int32_t *out_status
) {
    EmanVtEncoder *enc = (EmanVtEncoder *)calloc(1, sizeof(EmanVtEncoder));
    enc->cb = cb;
    enc->user_ctx = user_ctx;
    enc->width = width;
    enc->height = height;

    OSStatus st = VTCompressionSessionCreate(
        kCFAllocatorDefault,
        width,
        height,
        kCMVideoCodecType_H264,
        NULL,
        NULL,
        NULL,
        vt_output_callback,
        enc,
        &enc->session
    );
    if (out_status) *out_status = (int32_t)st;
    if (st != noErr || !enc->session) {
        free(enc);
        return NULL;
    }
    VTSessionSetProperty(enc->session, kVTCompressionPropertyKey_RealTime, kCFBooleanTrue);
    VTSessionSetProperty(enc->session, kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse);
    VTSessionSetProperty(enc->session, kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_Main_AutoLevel);
    CFNumberRef br = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &bitrate_bps);
    VTSessionSetProperty(enc->session, kVTCompressionPropertyKey_AverageBitRate, br);
    CFRelease(br);
    CFNumberRef fr = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &fps);
    VTSessionSetProperty(enc->session, kVTCompressionPropertyKey_ExpectedFrameRate, fr);
    CFRelease(fr);
    VTCompressionSessionPrepareToEncodeFrames(enc->session);
    return enc;
}

void eman_mac_vt_force_keyframe(void *ptr) {
    if (!ptr) return;
    EmanVtEncoder *enc = (EmanVtEncoder *)ptr;
    enc->force_keyframe = true;
}

int32_t eman_mac_vt_encode_synthetic(void *ptr, uint64_t timestamp_us, uint8_t frame_idx) {
    if (!ptr) return -1;
    EmanVtEncoder *enc = (EmanVtEncoder *)ptr;
    CVPixelBufferRef pb = NULL;
    CVReturn cr = CVPixelBufferCreate(
        kCFAllocatorDefault,
        enc->width,
        enc->height,
        kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        NULL,
        &pb
    );
    if (cr != kCVReturnSuccess || !pb) return (int32_t)cr;

    CVPixelBufferLockBaseAddress(pb, 0);
    uint8_t *y_base = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pb, 0);
    size_t y_stride = CVPixelBufferGetBytesPerRowOfPlane(pb, 0);
    for (int32_t r = 0; r < enc->height; r++) {
        memset(y_base + r * y_stride, (uint8_t)((r + frame_idx * 7) & 0xFF), (size_t)enc->width);
    }
    uint8_t *uv_base = (uint8_t *)CVPixelBufferGetBaseAddressOfPlane(pb, 1);
    size_t uv_stride = CVPixelBufferGetBytesPerRowOfPlane(pb, 1);
    for (int32_t r = 0; r < enc->height / 2; r++) {
        memset(uv_base + r * uv_stride, 128, (size_t)enc->width);
    }
    CVPixelBufferUnlockBaseAddress(pb, 0);

    CFMutableDictionaryRef props = NULL;
    if (enc->force_keyframe) {
        enc->force_keyframe = false;
        props = CFDictionaryCreateMutable(kCFAllocatorDefault, 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
        CFDictionarySetValue(props, kVTEncodeFrameOptionKey_ForceKeyFrame, kCFBooleanTrue);
    }
    CMTime pts = CMTimeMake((int64_t)timestamp_us, 1000000);
    OSStatus st = VTCompressionSessionEncodeFrame(enc->session, pb, pts, kCMTimeInvalid, props, NULL, NULL);
    if (props) CFRelease(props);
    CVPixelBufferRelease(pb);
    VTCompressionSessionCompleteFrames(enc->session, kCMTimeInvalid);
    return (int32_t)st;
}

void eman_mac_vt_destroy(void *ptr) {
    if (!ptr) return;
    EmanVtEncoder *enc = (EmanVtEncoder *)ptr;
    if (enc->session) {
        VTCompressionSessionInvalidate(enc->session);
        CFRelease(enc->session);
    }
    free(enc);
}

// --- CoreGraphics Input Injection ---
void eman_mac_cg_mouse(uint8_t action, uint8_t button, double x, double y, int32_t scroll_x, int32_t scroll_y) {
    CGPoint pt = CGPointMake(x, y);
    if (action == 4) { // Scroll
        CGEventRef ev = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitPixel, 2, scroll_y, scroll_x);
        if (ev) {
            CGEventPost(kCGHIDEventTap, ev);
            CFRelease(ev);
        }
        return;
    }
    CGEventType ev_type = kCGEventMouseMoved;
    CGMouseButton btn = kCGMouseButtonLeft;
    if (button == 2) btn = kCGMouseButtonRight;
    else if (button == 3) btn = kCGMouseButtonCenter;

    if (action == 0 || action == 1) {
        ev_type = kCGEventMouseMoved;
    } else if (action == 2) {
        ev_type = (button == 2) ? kCGEventRightMouseDown : (button == 3 ? kCGEventOtherMouseDown : kCGEventLeftMouseDown);
    } else if (action == 3) {
        ev_type = (button == 2) ? kCGEventRightMouseUp : (button == 3 ? kCGEventOtherMouseUp : kCGEventLeftMouseUp);
    }
    CGEventRef ev = CGEventCreateMouseEvent(NULL, ev_type, pt, btn);
    if (ev) {
        CGEventPost(kCGHIDEventTap, ev);
        CFRelease(ev);
    }
}

void eman_mac_cg_key(uint16_t vk, uint8_t down, uint64_t cg_flags) {
    CGEventRef ev = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)vk, down != 0);
    if (ev) {
        if (cg_flags != 0) CGEventSetFlags(ev, (CGEventFlags)cg_flags);
        CGEventPost(kCGHIDEventTap, ev);
        CFRelease(ev);
    }
}

void eman_mac_cg_text(const uint16_t *utf16, size_t len) {
    if (!utf16 || len == 0) return;
    CGEventRef down = CGEventCreateKeyboardEvent(NULL, 0, true);
    if (down) {
        CGEventKeyboardSetUnicodeString(down, (UniCharCount)len, (const UniChar *)utf16);
        CGEventPost(kCGHIDEventTap, down);
        CFRelease(down);
    }
    CGEventRef up = CGEventCreateKeyboardEvent(NULL, 0, false);
    if (up) {
        CGEventKeyboardSetUnicodeString(up, (UniCharCount)len, (const UniChar *)utf16);
        CGEventPost(kCGHIDEventTap, up);
        CFRelease(up);
    }
}

// --- NSPasteboard Clipboard ---
int64_t eman_mac_pasteboard_change_count(void) {
    @autoreleasepool {
        return (int64_t)[[NSPasteboard generalPasteboard] changeCount];
    }
}

int32_t eman_mac_pasteboard_get(char *out_buf, int32_t max_len) {
    @autoreleasepool {
        NSString *s = [[NSPasteboard generalPasteboard] stringForType:NSPasteboardTypeString];
        if (!s) return 0;
        const char *utf8 = [s UTF8String];
        if (!utf8) return 0;
        size_t len = strlen(utf8);
        if ((int32_t)len >= max_len) len = (size_t)(max_len - 1);
        memcpy(out_buf, utf8, len);
        out_buf[len] = '\0';
        return (int32_t)len;
    }
}

void eman_mac_pasteboard_set(const char *utf8) {
    @autoreleasepool {
        if (!utf8) return;
        NSString *s = [NSString stringWithUTF8String:utf8];
        if (!s) return;
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        [pb clearContents];
        [pb setString:s forType:NSPasteboardTypeString];
    }
}
