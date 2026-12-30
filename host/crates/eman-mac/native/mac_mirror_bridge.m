#import <AppKit/AppKit.h>
#import <CoreFoundation/CoreFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
#import <VideoToolbox/VideoToolbox.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>

typedef void (*EmanMirrorEventCb)(
    void *ctx,
    uint8_t kind,      // 1=MouseDown, 2=MouseMove, 3=MouseUp, 4=MouseCancel, 5=RightClick, 6=Scroll, 7=KeyChar, 8=KeyDown, 9=Nav, 10=Close
    double x,
    double y,
    int32_t delta_y,
    uint32_t key_code,
    uint32_t mods,
    const char *text_utf8
);

// ---------------------------------------------------------------------------
// Hardware H.264 Decoder (VTDecompressionSession -> IOSurface-backed BGRA)
// ---------------------------------------------------------------------------
typedef struct {
    VTDecompressionSessionRef session;
    CMVideoFormatDescriptionRef fmt_desc;
    CALayer *target_layer;
    uint32_t last_w;
    uint32_t last_h;
    uint32_t decoded_frames;
    uint32_t last_nonzero_probe;
} EmanVtDecoder;

static void eman_vt_output_cb(
    void *decompressionOutputRefCon,
    void *sourceFrameRefCon,
    OSStatus status,
    VTDecodeInfoFlags infoFlags,
    CVImageBufferRef imageBuffer,
    CMTime presentationTimeStamp,
    CMTime presentationDuration
) {
    (void)sourceFrameRefCon;
    (void)infoFlags;
    (void)presentationTimeStamp;
    (void)presentationDuration;
    if (status != noErr || imageBuffer == NULL) return;

    EmanVtDecoder *dec = (EmanVtDecoder *)decompressionOutputRefCon;
    dec->last_w = (uint32_t)CVPixelBufferGetWidth(imageBuffer);
    dec->last_h = (uint32_t)CVPixelBufferGetHeight(imageBuffer);
    dec->decoded_frames += 1;

    if (CVPixelBufferLockBaseAddress(imageBuffer, kCVPixelBufferLock_ReadOnly) == kCVReturnSuccess) {
        const uint8_t *base = (const uint8_t *)CVPixelBufferGetBaseAddress(imageBuffer);
        size_t bytes = CVPixelBufferGetDataSize(imageBuffer);
        uint32_t probe = 0;
        if (base != NULL && bytes >= 64) {
            for (size_t i = 0; i < 64; i += 4) {
                if (base[i] != 0 || base[i + 1] != 0 || base[i + 2] != 0) {
                    probe += 1;
                }
            }
        }
        dec->last_nonzero_probe = probe;
        CVPixelBufferUnlockBaseAddress(imageBuffer, kCVPixelBufferLock_ReadOnly);
    }

    if (dec->target_layer != nil) {
        IOSurfaceRef surface = CVPixelBufferGetIOSurface(imageBuffer);
        if (surface != NULL) {
            CFRetain(surface);
            CALayer *layer = dec->target_layer;
            dispatch_async(dispatch_get_main_queue(), ^{
                layer.contents = (__bridge id)surface;
                CFRelease(surface);
            });
        }
    }
}

void *eman_mac_vt_decoder_create(void *ns_view_ptr) {
    EmanVtDecoder *dec = (EmanVtDecoder *)calloc(1, sizeof(EmanVtDecoder));
    if (ns_view_ptr != NULL) {
        NSView *view = (__bridge NSView *)ns_view_ptr;
        dispatch_sync(dispatch_get_main_queue(), ^{
            view.wantsLayer = YES;
            dec->target_layer = view.layer;
        });
    }
    return dec;
}

static void eman_vt_decoder_reset_session(EmanVtDecoder *dec) {
    if (dec->session != NULL) {
        VTDecompressionSessionWaitForAsynchronousFrames(dec->session);
        VTDecompressionSessionInvalidate(dec->session);
        CFRelease(dec->session);
        dec->session = NULL;
    }
    if (dec->fmt_desc != NULL) {
        CFRelease(dec->fmt_desc);
        dec->fmt_desc = NULL;
    }
}

int32_t eman_mac_vt_decoder_decode(
    void *handle,
    const uint8_t *sps,
    size_t sps_len,
    const uint8_t *pps,
    size_t pps_len,
    const uint8_t *avcc_data,
    size_t avcc_len,
    bool format_changed,
    uint32_t *out_w,
    uint32_t *out_h,
    uint32_t *out_nonzero
) {
    if (handle == NULL || avcc_data == NULL || avcc_len == 0) return -1;
    EmanVtDecoder *dec = (EmanVtDecoder *)handle;

    if ((dec->session == NULL || format_changed) && sps != NULL && sps_len > 0 && pps != NULL && pps_len > 0) {
        eman_vt_decoder_reset_session(dec);
        const uint8_t *param_ptrs[2] = { sps, pps };
        size_t param_sizes[2] = { sps_len, pps_len };
        OSStatus st = CMVideoFormatDescriptionCreateFromH264ParameterSets(
            kCFAllocatorDefault, 2, param_ptrs, param_sizes, 4, &dec->fmt_desc);
        if (st != noErr || dec->fmt_desc == NULL) {
            return (int32_t)st;
        }

        NSDictionary *dstAttrs = @{
            (NSString *)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_32BGRA),
            (NSString *)kCVPixelBufferIOSurfacePropertiesKey : @{}
        };
        VTDecompressionOutputCallbackRecord cbRec;
        cbRec.decompressionOutputCallback = eman_vt_output_cb;
        cbRec.decompressionOutputRefCon = dec;

        st = VTDecompressionSessionCreate(
            kCFAllocatorDefault,
            dec->fmt_desc,
            NULL,
            (__bridge CFDictionaryRef)dstAttrs,
            &cbRec,
            &dec->session
        );
        if (st != noErr || dec->session == NULL) {
            return (int32_t)st;
        }
    }

    if (dec->session == NULL || dec->fmt_desc == NULL) return -2;

    CMBlockBufferRef blockBuf = NULL;
    OSStatus st = CMBlockBufferCreateWithMemoryBlock(
        kCFAllocatorDefault,
        NULL,
        avcc_len,
        kCFAllocatorDefault,
        NULL,
        0,
        avcc_len,
        0,
        &blockBuf
    );
    if (st != noErr || blockBuf == NULL) return (int32_t)st;

    st = CMBlockBufferReplaceDataBytes(avcc_data, blockBuf, 0, avcc_len);
    if (st != noErr) {
        CFRelease(blockBuf);
        return (int32_t)st;
    }

    CMSampleBufferRef sampleBuf = NULL;
    size_t sampleSize = avcc_len;
    st = CMSampleBufferCreateReady(
        kCFAllocatorDefault,
        blockBuf,
        dec->fmt_desc,
        1,
        0,
        NULL,
        1,
        &sampleSize,
        &sampleBuf
    );
    CFRelease(blockBuf);
    if (st != noErr || sampleBuf == NULL) return (int32_t)st;

    VTDecodeInfoFlags flagsOut = 0;
    st = VTDecompressionSessionDecodeFrame(dec->session, sampleBuf, 0, NULL, &flagsOut);
    CFRelease(sampleBuf);
    if (st != noErr) return (int32_t)st;

    if (out_w) *out_w = dec->last_w;
    if (out_h) *out_h = dec->last_h;
    if (out_nonzero) *out_nonzero = dec->last_nonzero_probe;
    return 0;
}

void eman_mac_vt_decoder_destroy(void *handle) {
    if (handle == NULL) return;
    EmanVtDecoder *dec = (EmanVtDecoder *)handle;
    eman_vt_decoder_reset_session(dec);
    dec->target_layer = nil;
    free(dec);
}

// ---------------------------------------------------------------------------
// Dark Floating Phone Mirror NSWindow (AppKit)
// ---------------------------------------------------------------------------
@interface EmanMirrorVideoView : NSView
@property (nonatomic, assign) EmanMirrorEventCb cb;
@property (nonatomic, assign) void *cbCtx;
@property (nonatomic, assign) BOOL isPressed;
@end

@implementation EmanMirrorVideoView
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)isFlipped { return YES; }
- (void)mouseDown:(NSEvent *)event {
    self.isPressed = YES;
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (self.cb) self.cb(self.cbCtx, 1, p.x, p.y, 0, 0, 0, NULL);
}
- (void)mouseDragged:(NSEvent *)event {
    if (!self.isPressed) return;
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (self.cb) self.cb(self.cbCtx, 2, p.x, p.y, 0, 0, 0, NULL);
}
- (void)mouseUp:(NSEvent *)event {
    if (!self.isPressed) return;
    self.isPressed = NO;
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (self.cb) self.cb(self.cbCtx, 3, p.x, p.y, 0, 0, 0, NULL);
}
- (void)rightMouseUp:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (self.cb) self.cb(self.cbCtx, 5, p.x, p.y, 0, 0, 0, NULL);
}
- (void)scrollWheel:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    int32_t dy = (int32_t)(event.scrollingDeltaY * 12.0);
    if (self.cb) self.cb(self.cbCtx, 6, p.x, p.y, dy, 0, 0, NULL);
}
- (void)keyDown:(NSEvent *)event {
    if (!self.cb) return;
    uint32_t mods = 0;
    if (event.modifierFlags & NSEventModifierFlagCommand) mods |= 1; // Map Cmd -> Ctrl on Android
    if (event.modifierFlags & NSEventModifierFlagControl) mods |= 1;
    if (event.modifierFlags & NSEventModifierFlagOption) mods |= 2;
    if (event.modifierFlags & NSEventModifierFlagShift) mods |= 4;
    NSString *chars = event.charactersIgnoringModifiers;
    if ((mods & 1) == 0 && event.characters.length > 0) {
        unichar uc = [event.characters characterAtIndex:0];
        if (uc >= 0x20 && uc != 0x7F) {
            self.cb(self.cbCtx, 7, 0, 0, 0, event.keyCode, mods, event.characters.UTF8String);
            return;
        }
    }
    self.cb(self.cbCtx, 8, 0, 0, 0, event.keyCode, mods, chars ? chars.UTF8String : NULL);
}
@end

@interface EmanMirrorWindowController : NSObject <NSWindowDelegate>
@property (nonatomic, strong) NSWindow *window;
@property (nonatomic, strong) EmanMirrorVideoView *videoView;
@property (nonatomic, strong) NSTextField *statusLabel;
@property (nonatomic, assign) EmanMirrorEventCb cb;
@property (nonatomic, assign) void *cbCtx;
@end

@implementation EmanMirrorWindowController
- (void)windowWillClose:(NSNotification *)notification {
    (void)notification;
    if (self.cb) self.cb(self.cbCtx, 10, 0, 0, 0, 0, 0, NULL);
}
- (void)windowDidResignKey:(NSNotification *)notification {
    (void)notification;
    if (self.videoView.isPressed) {
        self.videoView.isPressed = NO;
        if (self.cb) self.cb(self.cbCtx, 4, 0, 0, 0, 0, 0, NULL);
    }
}
- (void)onBack:(id)sender { (void)sender; if (self.cb) self.cb(self.cbCtx, 9, 0, 0, 0, 0, 0, NULL); }
- (void)onHome:(id)sender { (void)sender; if (self.cb) self.cb(self.cbCtx, 9, 0, 0, 0, 1, 0, NULL); }
- (void)onRecents:(id)sender { (void)sender; if (self.cb) self.cb(self.cbCtx, 9, 0, 0, 0, 2, 0, NULL); }
- (void)onDisconnect:(id)sender { (void)sender; if (self.cb) self.cb(self.cbCtx, 10, 0, 0, 0, 0, 0, NULL); }
@end

typedef struct {
    EmanMirrorWindowController *ctrl;
} EmanMirrorWinHandle;

void *eman_mac_mirror_window_create(
    const char *device_name,
    uint32_t win_w,
    uint32_t win_h,
    EmanMirrorEventCb cb,
    void *ctx,
    void **out_video_view
) {
    EmanMirrorWinHandle *wh = (EmanMirrorWinHandle *)calloc(1, sizeof(EmanMirrorWinHandle));
    NSString *title = device_name ? [NSString stringWithFormat:@"eman — %s", device_name] : @"eman";
    dispatch_sync(dispatch_get_main_queue(), ^{
        EmanMirrorWindowController *ctrl = [[EmanMirrorWindowController alloc] init];
        ctrl.cb = cb;
        ctrl.cbCtx = ctx;

        NSRect frame = NSMakeRect(120, 120, win_w, win_h);
        NSWindow *win = [[NSWindow alloc]
            initWithContentRect:frame
                      styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable)
                        backing:NSBackingStoreBuffered
                          defer:NO];
        win.title = title;
        win.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
        win.backgroundColor = [NSColor colorWithRed:11.0/255.0 green:11.0/255.0 blue:11.0/255.0 alpha:1.0];
        win.delegate = ctrl;

        NSView *content = win.contentView;
        EmanMirrorVideoView *vv = [[EmanMirrorVideoView alloc] initWithFrame:NSMakeRect(0, 36, win_w, win_h - 36)];
        vv.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        vv.cb = cb;
        vv.cbCtx = ctx;
        [content addSubview:vv];

        NSView *bar = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, win_w, 36)];
        bar.autoresizingMask = NSViewWidthSizable | NSViewMaxYMargin;
        bar.wantsLayer = YES;
        bar.layer.backgroundColor = [NSColor colorWithRed:20.0/255.0 green:20.0/255.0 blue:20.0/255.0 alpha:1.0].CGColor;
        [content addSubview:bar];

        NSTextField *lbl = [NSTextField labelWithString:@"View"];
        lbl.frame = NSMakeRect(10, 8, 90, 20);
        lbl.textColor = [NSColor colorWithRed:142.0/255.0 green:142.0/255.0 blue:147.0/255.0 alpha:1.0];
        lbl.font = [NSFont systemFontOfSize:11 weight:NSFontWeightMedium];
        [bar addSubview:lbl];

        NSButton *bBack = [NSButton buttonWithTitle:@"<" target:ctrl action:@selector(onBack:)];
        bBack.frame = NSMakeRect((CGFloat)win_w - 146, 5, 26, 26);
        bBack.autoresizingMask = NSViewMinXMargin;
        [bar addSubview:bBack];

        NSButton *bHome = [NSButton buttonWithTitle:@"O" target:ctrl action:@selector(onHome:)];
        bHome.frame = NSMakeRect((CGFloat)win_w - 116, 5, 26, 26);
        bHome.autoresizingMask = NSViewMinXMargin;
        [bar addSubview:bHome];

        NSButton *bRec = [NSButton buttonWithTitle:@"[]" target:ctrl action:@selector(onRecents:)];
        bRec.frame = NSMakeRect((CGFloat)win_w - 86, 5, 26, 26);
        bRec.autoresizingMask = NSViewMinXMargin;
        [bar addSubview:bRec];

        NSButton *bDisc = [NSButton buttonWithTitle:@"X" target:ctrl action:@selector(onDisconnect:)];
        bDisc.frame = NSMakeRect((CGFloat)win_w - 36, 5, 28, 26);
        bDisc.autoresizingMask = NSViewMinXMargin;
        bDisc.bezelColor = [NSColor systemRedColor];
        [bar addSubview:bDisc];

        ctrl.window = win;
        ctrl.videoView = vv;
        ctrl.statusLabel = lbl;
        wh->ctrl = ctrl;
        if (out_video_view) *out_video_view = (__bridge void *)vv;
        [win makeKeyAndOrderFront:nil];
    });
    return wh;
}

void eman_mac_mirror_window_resize(void *handle, uint32_t win_w, uint32_t win_h, const char *badge, uint32_t fps) {
    if (!handle) return;
    EmanMirrorWinHandle *wh = (EmanMirrorWinHandle *)handle;
    NSString *badgeStr = badge ? [NSString stringWithUTF8String:badge] : @"View";
    dispatch_async(dispatch_get_main_queue(), ^{
        [wh->ctrl.window setContentSize:NSMakeSize(win_w, win_h)];
        wh->ctrl.statusLabel.stringValue = [NSString stringWithFormat:@"%@ • %uf", badgeStr, fps];
    });
}

void eman_mac_mirror_window_destroy(void *handle) {
    if (!handle) return;
    EmanMirrorWinHandle *wh = (EmanMirrorWinHandle *)handle;
    EmanMirrorWindowController *ctrl = wh->ctrl;
    wh->ctrl = nil;
    dispatch_async(dispatch_get_main_queue(), ^{
        [ctrl.window close];
    });
    free(wh);
}

void eman_mac_work_area(uint32_t *out_w, uint32_t *out_h) {
    __block uint32_t w = 1440;
    __block uint32_t h = 900;
    dispatch_sync(dispatch_get_main_queue(), ^{
        NSScreen *scr = [NSScreen mainScreen];
        if (scr) {
            NSRect vf = scr.visibleFrame;
            w = (uint32_t)vf.size.width;
            h = (uint32_t)vf.size.height;
        }
    });
    if (out_w) *out_w = w;
    if (out_h) *out_h = h;
}

char *eman_mac_clipboard_read_utf8(void) {
    __block char *res = NULL;
    dispatch_sync(dispatch_get_main_queue(), ^{
        NSString *s = [[NSPasteboard generalPasteboard] stringForType:NSPasteboardTypeString];
        if (s != nil && s.length > 0) {
            res = strdup(s.UTF8String);
        }
    });
    return res;
}

void eman_mac_clipboard_write_utf8(const char *text_utf8) {
    if (!text_utf8) return;
    NSString *s = [NSString stringWithUTF8String:text_utf8];
    if (!s) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        [pb clearContents];
        [pb setString:s forType:NSPasteboardTypeString];
    });
}

void eman_mac_free_cstr(char *p) {
    if (p) free(p);
}
