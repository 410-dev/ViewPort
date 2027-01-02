// iOS services for the Rust side (`src/ios.rs`): the folder picker with bookmarks, the photo
// library, and decoding through ImageIO and AVFoundation. Plain C functions; strings are
// UTF-8 JSON and, like byte buffers, are malloc'd for the caller to free.
// Everything here blocks, so never call it from the main thread, except where it says so.

@import AVFoundation;
@import Foundation;
@import ImageIO;
@import Photos;
@import UIKit;
@import UniformTypeIdentifiers;

static char *vp_json(id obj) {
    NSData *d = [NSJSONSerialization dataWithJSONObject:obj options:0 error:nil];
    if (!d) return NULL;
    char *out = malloc(d.length + 1);
    memcpy(out, d.bytes, d.length);
    out[d.length] = 0;
    return out;
}

static void *vp_bytes(NSData *d, size_t *len) {
    if (!d.length) return NULL;
    void *out = malloc(d.length);
    memcpy(out, d.bytes, d.length);
    *len = d.length;
    return out;
}

// ---------------------------------------------------------------- folders outside the app

/// URLs whose access was started; it lasts as long as the process.
static NSMutableDictionary<NSString *, NSURL *> *vp_open_urls(void) {
    static NSMutableDictionary *d;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ d = [NSMutableDictionary new]; });
    return d;
}

static void vp_start(NSURL *url) {
    BOOL ok = [url startAccessingSecurityScopedResource];
    NSMutableDictionary *open = vp_open_urls();
    @synchronized(open) {
        NSURL *old = open[url.path];
        open[url.path] = ok ? url : nil;
        [old stopAccessingSecurityScopedResource];
    }
}

static NSString *vp_bookmark(NSURL *url) {
    return [[url bookmarkDataWithOptions:0 includingResourceValuesForKeys:nil relativeToURL:nil error:nil] base64EncodedStringWithOptions:0];
}

@interface VPPicker : NSObject <UIDocumentPickerDelegate, UIAdaptivePresentationControllerDelegate>
@property (nonatomic, strong) NSURL *url;
@property (nonatomic, strong) dispatch_semaphore_t done;
@property (nonatomic) BOOL finished;
@end

@implementation VPPicker
- (void)finish:(NSURL *)url {
    if (self.finished) return;
    self.finished = YES;
    self.url = url;
    dispatch_semaphore_signal(self.done);
}
- (void)documentPicker:(UIDocumentPickerViewController *)c didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls { [self finish:urls.firstObject]; }
- (void)documentPickerWasCancelled:(UIDocumentPickerViewController *)c { [self finish:nil]; }
- (void)presentationControllerDidDismiss:(UIPresentationController *)c { [self finish:nil]; }
@end

static UIViewController *vp_top(void) {
    for (UIScene *s in UIApplication.sharedApplication.connectedScenes) {
        if (![s isKindOfClass:UIWindowScene.class]) continue;
        for (UIWindow *w in ((UIWindowScene *)s).windows) {
            if (!w.rootViewController || w.hidden) continue;
            UIViewController *c = w.rootViewController;
            while (c.presentedViewController && !c.presentedViewController.isBeingDismissed) c = c.presentedViewController;
            return c;
        }
    }
    return nil;
}

/// {path, bookmark} of the picked folder (or file), {} when cancelled.
char *vp_ios_pick(bool folder) {
    @autoreleasepool {
        VPPicker *p = [VPPicker new];
        p.done = dispatch_semaphore_create(0);
        dispatch_async(dispatch_get_main_queue(), ^{
            UIViewController *top = vp_top();
            if (!top) return [p finish:nil];
            UIDocumentPickerViewController *c =
                [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:@[ folder ? UTTypeFolder : UTTypeItem ] asCopy:NO];
            c.delegate = p;
            [top presentViewController:c animated:YES completion:nil];
            c.presentationController.delegate = p;
        });
        dispatch_semaphore_wait(p.done, DISPATCH_TIME_FOREVER);
        if (!p.url) return vp_json(@{});
        vp_start(p.url);
        NSMutableDictionary *out = [@{@"path" : p.url.path} mutableCopy];
        out[@"bookmark"] = vp_bookmark(p.url);
        return vp_json(out);
    }
}

/// Reopens a picked place: {path, bookmark?} (a new bookmark when the old one went stale).
char *vp_ios_reopen(const char *bookmark) {
    @autoreleasepool {
        NSData *d = [[NSData alloc] initWithBase64EncodedString:@(bookmark) options:0];
        BOOL stale = NO;
        NSURL *url = d ? [NSURL URLByResolvingBookmarkData:d options:NSURLBookmarkResolutionWithoutUI relativeToURL:nil bookmarkDataIsStale:&stale error:nil] : nil;
        if (!url.path) return NULL;
        vp_start(url);
        NSMutableDictionary *out = [@{@"path" : url.path} mutableCopy];
        if (stale) out[@"bookmark"] = vp_bookmark(url);
        return vp_json(out);
    }
}

// ---------------------------------------------------------------- photo library

/// PHAuthorizationStatus; asks the user first when `ask` and not decided yet.
int vp_ios_photos_access(bool ask) {
    PHAuthorizationStatus s = [PHPhotoLibrary authorizationStatusForAccessLevel:PHAccessLevelReadWrite];
    if (s != PHAuthorizationStatusNotDetermined || !ask) return (int)s;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block PHAuthorizationStatus got = s;
    [PHPhotoLibrary requestAuthorizationForAccessLevel:PHAccessLevelReadWrite handler:^(PHAuthorizationStatus r) {
        got = r;
        dispatch_semaphore_signal(done);
    }];
    dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
    return (int)got;
}

/// The items of an album: "" = the library, "smart:<subtype>", or a collection's identifier.
/// nil when there is no such album.
static PHFetchResult<PHAsset *> *vp_assets(NSString *album) {
    PHFetchOptions *o = [PHFetchOptions new];
    o.sortDescriptors = @[ [NSSortDescriptor sortDescriptorWithKey:@"creationDate" ascending:YES] ];
    if (!album.length) return [PHAsset fetchAssetsWithOptions:o];
    PHAssetCollection *c;
    if ([album hasPrefix:@"smart:"]) {
        NSInteger sub = [album substringFromIndex:6].integerValue;
        o.includeHiddenAssets = sub == PHAssetCollectionSubtypeSmartAlbumAllHidden;
        c = [PHAssetCollection fetchAssetCollectionsWithType:PHAssetCollectionTypeSmartAlbum subtype:sub options:nil].firstObject;
    } else {
        c = [PHAssetCollection fetchAssetCollectionsWithLocalIdentifiers:@[ album ] options:nil].firstObject;
    }
    return c ? [PHAsset fetchAssetsInAssetCollection:c options:o] : nil;
}

/// Number of items, -1 when there is no such album.
long vp_ios_photo_count(const char *album) {
    @autoreleasepool {
        PHFetchResult *r = vp_assets(@(album));
        return r ? (long)r.count : -1;
    }
}

/// [{id, name, count}]: the smart albums worth having, then the user's own.
char *vp_ios_photo_albums(void) {
    @autoreleasepool {
        NSMutableArray *out = [NSMutableArray array];
        void (^add)(NSString *, NSString *) = ^(NSString *key, NSString *name) {
            PHFetchResult *r = vp_assets(key);
            if (r) [out addObject:@{@"id" : key, @"name" : name ?: @"", @"count" : @(r.count)}];
        };
        add(@"", nil);
        for (NSNumber *sub in @[
                 @(PHAssetCollectionSubtypeSmartAlbumFavorites), @(PHAssetCollectionSubtypeSmartAlbumVideos),
                 @(PHAssetCollectionSubtypeSmartAlbumSelfPortraits), @(PHAssetCollectionSubtypeSmartAlbumScreenshots),
                 @(PHAssetCollectionSubtypeSmartAlbumAllHidden)
             ]) {
            PHAssetCollection *c = [PHAssetCollection fetchAssetCollectionsWithType:PHAssetCollectionTypeSmartAlbum subtype:sub.integerValue options:nil].firstObject;
            NSString *key = [NSString stringWithFormat:@"smart:%@", sub];
            if (c) add(key, c.localizedTitle);
            // The app explains why this one can be unavailable.
            else if (sub.integerValue == PHAssetCollectionSubtypeSmartAlbumAllHidden) [out addObject:@{@"id" : key, @"name" : @"", @"count" : @0}];
        }
        for (PHAssetCollection *c in [PHAssetCollection fetchAssetCollectionsWithType:PHAssetCollectionTypeAlbum subtype:PHAssetCollectionSubtypeAny options:nil])
            add(c.localIdentifier, c.localizedTitle);
        return vp_json(out);
    }
}

/// The file of an asset as the Photos app shows it (edits applied), and the original, which
/// names it. Live Photos count as their still picture.
static PHAssetResource *vp_resource(PHAsset *a, PHAssetResource **original, BOOL *edited) {
    BOOL video = a.mediaType == PHAssetMediaTypeVideo;
    PHAssetResource *plain = nil, *full = nil;
    for (PHAssetResource *r in [PHAssetResource assetResourcesForAsset:a]) {
        if (r.type == (video ? PHAssetResourceTypeVideo : PHAssetResourceTypePhoto)) plain = plain ?: r;
        if (r.type == (video ? PHAssetResourceTypeFullSizeVideo : PHAssetResourceTypeFullSizePhoto)) full = full ?: r;
    }
    *original = plain ?: full;
    *edited = full != nil;
    return full ?: plain;
}

// Newer names of these properties are looked up at run time: `@available` needs a runtime
// function the Rust linker does not provide.
static NSString *vp_resource_name(PHAssetResource *r) {
    NSString *n = [r respondsToSelector:@selector(filename)] ? r.filename : nil;
    return n ?: r.originalFilename;
}

static NSNumber *vp_resource_size(PHAssetResource *r) {
    if ([r respondsToSelector:@selector(dataSize)]) return r.dataSize ?: @0;
    @try { // before iOS 27 there was no public property
        id v = [r valueForKey:@"fileSize"];
        return [v isKindOfClass:NSNumber.class] ? v : @0;
    } @catch (NSException *e) {
        return @0;
    }
}

static NSNumber *vp_ms(NSDate *d) { return @((long long)(d.timeIntervalSince1970 * 1000)); }

/// [{id, name, size, width, height, created, modified}]; NULL when there is no such album.
char *vp_ios_photo_list(const char *album) {
    @autoreleasepool {
        PHFetchResult<PHAsset *> *all = vp_assets(@(album));
        if (!all) return NULL;
        NSMutableArray *out = [NSMutableArray arrayWithCapacity:all.count];
        for (PHAsset *a in all) {
            @autoreleasepool {
                if (a.mediaType != PHAssetMediaTypeImage && a.mediaType != PHAssetMediaTypeVideo) continue;
                PHAssetResource *original;
                BOOL edited;
                PHAssetResource *r = vp_resource(a, &original, &edited);
                NSString *name = original ? vp_resource_name(original) : nil;
                if (!r || !name.length) continue;
                NSMutableDictionary *e = [@{
                    @"id" : a.localIdentifier, @"name" : name, @"size" : vp_resource_size(r),
                    @"width" : @(a.pixelWidth), @"height" : @(a.pixelHeight)
                } mutableCopy];
                if (a.creationDate) e[@"created"] = vp_ms(a.creationDate);
                // `modificationDate` also moves when nothing in the picture changed.
                NSDate *m = edited ? a.modificationDate : a.creationDate;
                if (m) e[@"modified"] = vp_ms(m);
                [out addObject:e];
            }
        }
        return vp_json(out);
    }
}

/// [identifier] of an album's items, without looking at their files.
char *vp_ios_photo_ids(const char *album) {
    @autoreleasepool {
        PHFetchResult<PHAsset *> *all = vp_assets(@(album));
        if (!all) return NULL;
        NSMutableArray *out = [NSMutableArray arrayWithCapacity:all.count];
        for (PHAsset *a in all) [out addObject:a.localIdentifier];
        return vp_json(out);
    }
}

static PHAsset *vp_asset(const char *identifier) {
    PHFetchOptions *o = [PHFetchOptions new];
    o.includeHiddenAssets = YES;
    return [PHAsset fetchAssetsWithLocalIdentifiers:@[ @(identifier) ] options:o].firstObject;
}

/// When the asset was last changed in any way (ms).
long long vp_ios_photo_version(const char *identifier) {
    @autoreleasepool {
        NSDate *d = vp_asset(identifier).modificationDate;
        return d ? vp_ms(d).longLongValue : 0;
    }
}

/// Length of a video (ms); -1 when the item is gone.
long long vp_ios_photo_duration(const char *identifier) {
    @autoreleasepool {
        PHAsset *a = vp_asset(identifier);
        return a ? (long long)(a.duration * 1000) : -1;
    }
}

/// Called with 0...1 while an original is downloaded; returning true gives up (videos).
typedef bool (*vp_progress)(void *ctx, double done);

static NSDictionary *vp_failed(NSError *e, BOOL network) {
    // Without the network this is how an original that is only in iCloud shows.
    // Not `@(!network)`: `!` gives an int in C, which JSON writes as 1 and Rust refuses as a bool.
    return @{@"error" : e.localizedDescription ?: @"failed", @"away" : network ? @NO : @YES};
}

/// A readable path of an asset's file: where the library keeps it (videos), otherwise a copy
/// written to `copy`. Downloads from iCloud only if `network`. {path} or {error, away}.
char *vp_ios_photo_file(const char *identifier, const char *copy, bool network, vp_progress progress, void *ctx) {
    @autoreleasepool {
        PHAsset *a = vp_asset(identifier);
        if (!a) return vp_json(@{@"error" : @"not in the photo library"});
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        // `ctx` is the caller's: a report that comes late must not reach it.
        NSObject *gate = [NSObject new];
        __block BOOL over = NO;
        BOOL (^report)(double) = ^BOOL(double p) {
            @synchronized(gate) { return !over && progress(ctx, p); }
        };
        if (a.mediaType == PHAssetMediaTypeVideo) {
            static NSCache<NSString *, AVURLAsset *> *videos; // the path is readable while the asset lives
            static dispatch_once_t once;
            dispatch_once(&once, ^{ videos = [NSCache new]; videos.countLimit = 64; });
            __block AVURLAsset *v = [videos objectForKey:a.localIdentifier];
            __block NSError *err;
            __block BOOL composed = NO;
            if (!v) {
                PHVideoRequestOptions *o = [PHVideoRequestOptions new];
                o.networkAccessAllowed = network;
                o.deliveryMode = PHVideoRequestOptionsDeliveryModeHighQualityFormat;
                if (network) o.progressHandler = ^(double p, NSError *e, BOOL *stop, NSDictionary *i) { if (report(p)) *stop = YES; };
                [PHImageManager.defaultManager requestAVAssetForVideo:a options:o resultHandler:^(AVAsset *r, AVAudioMix *m, NSDictionary *i) {
                    if ([r isKindOfClass:AVURLAsset.class]) v = (AVURLAsset *)r;
                    composed = r && !v;
                    err = i[PHImageErrorKey];
                    dispatch_semaphore_signal(done);
                }];
                dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
            }
            if (v.URL.isFileURL && access(v.URL.fileSystemRepresentation, R_OK) == 0) {
                @synchronized(gate) { over = YES; }
                [videos setObject:v forKey:a.localIdentifier];
                return vp_json(@{@"path" : v.URL.path});
            }
            if (!v && !composed) {
                @synchronized(gate) { over = YES; }
                return vp_json(vp_failed(err, network));
            }
            // Slow motion comes as a composition without a file: copied below.
        }
        PHAssetResource *original;
        BOOL edited;
        PHAssetResource *r = vp_resource(a, &original, &edited);
        if (!r) return vp_json(@{@"error" : @"no file for this item"});
        PHAssetResourceRequestOptions *o = [PHAssetResourceRequestOptions new];
        o.networkAccessAllowed = network;
        if (network) o.progressHandler = ^(double p) { report(p); };
        __block NSError *err;
        [PHAssetResourceManager.defaultManager writeDataForAssetResource:r toFile:[NSURL fileURLWithPath:@(copy)] options:o completionHandler:^(NSError *e) {
            err = e;
            dispatch_semaphore_signal(done);
        }];
        dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
        @synchronized(gate) { over = YES; }
        return vp_json(err ? vp_failed(err, network) : @{@"path" : @(copy)});
    }
}

// ---------------------------------------------------------------- decoding

static BOOL vp_has_alpha(CGImageRef i) {
    CGImageAlphaInfo a = CGImageGetAlphaInfo(i);
    return a == kCGImageAlphaFirst || a == kCGImageAlphaLast || a == kCGImageAlphaPremultipliedFirst || a == kCGImageAlphaPremultipliedLast;
}

static void *vp_encode(CGImageRef i, int quality, bool png, size_t *len) {
    NSMutableData *d = [NSMutableData data];
    CGImageDestinationRef dst = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)d, (__bridge CFStringRef)(png ? UTTypePNG : UTTypeJPEG).identifier, 1, NULL);
    if (!dst) return NULL;
    CGImageDestinationAddImage(dst, i, (__bridge CFDictionaryRef) @{(id)kCGImageDestinationLossyCompressionQuality : @(quality / 100.0)});
    BOOL ok = CGImageDestinationFinalize(dst);
    CFRelease(dst);
    return ok ? vp_bytes(d, len) : NULL;
}

/// A picture of an asset at most `edge` px long (JPEG), from what Photos has on the phone
/// (never downloaded).
void *vp_ios_photo_preview(const char *identifier, int edge, int quality, size_t *len, int *w, int *h) {
    @autoreleasepool {
        PHAsset *a = vp_asset(identifier);
        if (!a) return NULL;
        PHImageRequestOptions *o = [PHImageRequestOptions new];
        o.synchronous = YES;
        o.networkAccessAllowed = NO;
        o.deliveryMode = PHImageRequestOptionsDeliveryModeHighQualityFormat;
        o.resizeMode = PHImageRequestOptionsResizeModeExact;
        __block UIImage *img;
        double k = MIN(1.0, (double)edge / MAX(1, MAX(a.pixelWidth, a.pixelHeight)));
        CGSize size = CGSizeMake(MAX(1, round(a.pixelWidth * k)), MAX(1, round(a.pixelHeight * k)));
        [PHImageManager.defaultManager requestImageForAsset:a targetSize:size contentMode:PHImageContentModeAspectFit options:o
                                              resultHandler:^(UIImage *r, NSDictionary *i) { img = r; }];
        if (!img) { // only in iCloud: the smaller picture the phone keeps
            o.deliveryMode = PHImageRequestOptionsDeliveryModeFastFormat;
            o.resizeMode = PHImageRequestOptionsResizeModeFast;
            [PHImageManager.defaultManager requestImageForAsset:a targetSize:size contentMode:PHImageContentModeAspectFit options:o
                                                  resultHandler:^(UIImage *r, NSDictionary *i) { img = r; }];
        }
        if (!img) return NULL;
        NSData *d = UIImageJPEGRepresentation(img, quality / 100.0);
        *w = (int)round(img.size.width * img.scale);
        *h = (int)round(img.size.height * img.scale);
        return vp_bytes(d, len);
    }
}

/// An image file decoded upright, at most `edge` px long (0: full size).
void *vp_ios_scaled_image(const char *path, int edge, int quality, size_t *len, int *w, int *h, bool *png) {
    @autoreleasepool {
        CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:@(path)], (__bridge CFDictionaryRef) @{(id)kCGImageSourceShouldCache : @NO});
        if (!src) return NULL;
        NSMutableDictionary *o = [@{
            (id)kCGImageSourceCreateThumbnailFromImageAlways : @YES, (id)kCGImageSourceCreateThumbnailWithTransform : @YES,
            (id)kCGImageSourceShouldCacheImmediately : @YES
        } mutableCopy];
        if (edge > 0) o[(id)kCGImageSourceThumbnailMaxPixelSize] = @(edge);
        CGImageRef i = CGImageSourceCreateThumbnailAtIndex(src, CGImageSourceGetPrimaryImageIndex(src), (__bridge CFDictionaryRef)o);
        CFRelease(src);
        if (!i) return NULL;
        *w = (int)CGImageGetWidth(i);
        *h = (int)CGImageGetHeight(i);
        *png = vp_has_alpha(i);
        void *out = vp_encode(i, quality, *png, len);
        CGImageRelease(i);
        return out;
    }
}

static NSString *vp_codec(AVAssetTrack *t) {
    if (!t.formatDescriptions.count) return nil;
    FourCharCode c = CMFormatDescriptionGetMediaSubType((__bridge CMFormatDescriptionRef)t.formatDescriptions.firstObject);
    switch (c) {
        case kCMVideoCodecType_H264: return @"h264";
        case kCMVideoCodecType_HEVC: case kCMVideoCodecType_HEVCWithAlpha: return @"hevc";
        case kCMVideoCodecType_AV1: return @"av1";
        case kCMVideoCodecType_VP9: return @"vp9";
        case kCMVideoCodecType_MPEG4Video: return @"mpeg4";
        case kAudioFormatMPEG4AAC: return @"aac";
        case kAudioFormatMPEGLayer3: return @"mp3";
        case kAudioFormatAC3: return @"ac3";
        case kAudioFormatLinearPCM: return @"pcm";
    }
    char s[5] = {(char)(c >> 24), (char)(c >> 16), (char)(c >> 8), (char)c, 0};
    return [[NSString stringWithCString:s encoding:NSISOLatin1StringEncoding] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
}

/// `OsProbe` as JSON; NULL when AVFoundation cannot read the file.
char *vp_ios_probe(const char *path) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithPath:@(path)];
        AVURLAsset *a = [AVURLAsset URLAssetWithURL:url options:nil];
        AVAssetTrack *v = [a tracksWithMediaType:AVMediaTypeVideo].firstObject;
        AVAssetTrack *s = [a tracksWithMediaType:AVMediaTypeAudio].firstObject;
        if (!v) return NULL;
        CGSize size = CGRectApplyAffineTransform((CGRect){CGPointZero, v.naturalSize}, v.preferredTransform).size;
        NSMutableDictionary *out = [@{
            @"container" : url.pathExtension.lowercaseString, @"width" : @((int)fabs(round(size.width))),
            @"height" : @((int)fabs(round(size.height))), @"playable" : @(a.playable)
        } mutableCopy];
        double secs = CMTimeGetSeconds(a.duration);
        if (isfinite(secs)) out[@"durationMs"] = @((long long)(secs * 1000));
        if (v.nominalFrameRate > 0) out[@"frameRate"] = @(v.nominalFrameRate);
        out[@"videoCodec"] = vp_codec(v);
        if (s) out[@"audioCodec"] = vp_codec(s);
        return vp_json(out);
    }
}

/// A video frame as JPEG, at most `edge` px long (0: full size).
void *vp_ios_frame(const char *path, long long at_ms, int edge, int quality, bool exact, size_t *len) {
    @autoreleasepool {
        AVURLAsset *a = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:@(path)] options:nil];
        AVAssetImageGenerator *g = [AVAssetImageGenerator assetImageGeneratorWithAsset:a];
        g.appliesPreferredTrackTransform = YES;
        if (edge > 0) g.maximumSize = CGSizeMake(edge, edge);
        if (exact) g.requestedTimeToleranceBefore = g.requestedTimeToleranceAfter = kCMTimeZero;
        CGImageRef i = [g copyCGImageAtTime:CMTimeMake(at_ms, 1000) actualTime:NULL error:nil];
        if (!i) return NULL;
        void *out = vp_encode(i, quality, false, len);
        CGImageRelease(i);
        return out;
    }
}

// ---------------------------------------------------------------- start

/// Until the page draws, the WebView is white: gives it and what is around it the theme's
/// background (0xRRGGBB, for dark and light system appearance). Main thread.
void vp_ios_start_color(void *webview, unsigned dark, unsigned light) {
    UIColor *(^rgb)(unsigned) = ^(unsigned c) {
        return [UIColor colorWithRed:((c >> 16) & 255) / 255.0 green:((c >> 8) & 255) / 255.0 blue:(c & 255) / 255.0 alpha:1];
    };
    UIColor *color = [UIColor colorWithDynamicProvider:^(UITraitCollection *t) {
        return rgb(t.userInterfaceStyle == UIUserInterfaceStyleLight ? light : dark);
    }];
    UIView *view = (__bridge UIView *)webview;
    view.opaque = NO;
    for (UIView *v = view; v; v = v.superview) v.backgroundColor = color;
    view.window.rootViewController.view.backgroundColor = color;
}
