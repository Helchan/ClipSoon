//! Lossless image transcoding through the system ImageIO framework.
//!
//! The spec suggests `NSBitmapImageRep::representationUsingType(PNG)`, but in
//! `objc2-app-kit 0.3` the `NSBitmapImageRep` class itself is gated behind the
//! crate's `NSImageRep` feature, which the current `Cargo.toml` does not enable
//! (`"NSBitmapImageRep"` alone is not enough). ImageIO gives the same result
//! without touching the enabled feature set: `CGImageSource` decodes TIFF/PNG
//! into a `CGImage` and `CGImageDestination` re-encodes it as PNG without
//! resampling, so pixels are preserved bit for bit.
//!
//! If the project later enables `objc2-app-kit`'s `NSImageRep` feature, this
//! module can be swapped for the AppKit implementation without touching any
//! caller.

use objc2_core_foundation::{CFData, CFMutableData, CFRetained, CFString, Type};
use std::ffi::c_void;

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    fn CGImageSourceCreateWithData(data: *const c_void, options: *const c_void) -> *mut c_void;
    fn CGImageSourceCreateImageAtIndex(
        source: *mut c_void,
        index: usize,
        options: *const c_void,
    ) -> *mut c_void;
    fn CGImageDestinationCreateWithData(
        data: *mut c_void,
        uti: *const c_void,
        count: usize,
        options: *const c_void,
    ) -> *mut c_void;
    fn CGImageDestinationAddImage(
        destination: *mut c_void,
        image: *mut c_void,
        properties: *const c_void,
    );
    fn CGImageDestinationFinalize(destination: *mut c_void) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    /// `CFRelease(CFTypeRef)`; the retained types below are immutable CF objects.
    fn CFRelease(value: *const c_void);
}

/// An image decoded and re-encoded as PNG plus its pixel dimensions.
pub(crate) struct TranscodedImage {
    pub bytes: Vec<u8>,
    pub width: i64,
    pub height: i64,
}

/// Decode an arbitrary raster representation (TIFF, PNG, …) and encode it as a
/// lossless PNG. Returns `None` for data ImageIO cannot decode (PDF, HTML,
/// broken payloads), which callers treat as "ignore this capture".
pub(crate) fn to_png(input: &[u8]) -> Option<TranscodedImage> {
    let bytes = transcode(input, "public.png")?;
    // The PNG container written by ImageIO always carries a valid IHDR chunk,
    // so the dimensions can be read without another framework round trip.
    let (width, height) = crate::imageutil::png_dimensions(&bytes)?;
    Some(TranscodedImage {
        bytes,
        width: i64::from(width),
        height: i64::from(height),
    })
}

/// Re-encode a PNG as TIFF so legacy readers (`public.tiff`) keep working.
pub(crate) fn to_tiff(input: &[u8]) -> Option<Vec<u8>> {
    transcode(input, "public.tiff")
}

/// Decode `input` with ImageIO and write it back out using `uti`.
fn transcode(input: &[u8], uti: &str) -> Option<Vec<u8>> {
    if input.is_empty() {
        return None;
    }
    let source_data = CFData::from_bytes(input);
    let source = unsafe { CGImageSourceCreateWithData(cf_ptr(&source_data), std::ptr::null()) };
    if source.is_null() {
        return None;
    }
    let image = unsafe { CGImageSourceCreateImageAtIndex(source, 0, std::ptr::null()) };
    // SAFETY: `source` came from a Create function and is not used afterwards.
    unsafe { CFRelease(source.cast()) };
    if image.is_null() {
        return None;
    }

    let output = CFMutableData::new(None, 0)?;
    let uti = CFString::from_str(uti);
    let destination = unsafe {
        CGImageDestinationCreateWithData(cf_mut_ptr(&output), cf_ptr(&uti), 1, std::ptr::null())
    };
    if destination.is_null() {
        // SAFETY: `image` was created above and is no longer used.
        unsafe { CFRelease(image.cast()) };
        return None;
    }
    // SAFETY: both objects are live CF objects of the documented types.
    unsafe { CGImageDestinationAddImage(destination, image, std::ptr::null()) };
    let finished = unsafe { CGImageDestinationFinalize(destination) };
    // SAFETY: `destination`/`image` are released exactly once here.
    unsafe {
        CFRelease(destination.cast());
        CFRelease(image.cast());
    }
    if !finished {
        return None;
    }
    // `CFMutableData` derefs to `CFData`, so the bytes can be copied out directly.
    Some(output.to_vec())
}

/// Borrow a `CFRetained` as a raw `*const c_void` for the C API.
fn cf_ptr<T: Type>(value: &CFRetained<T>) -> *const c_void {
    CFRetained::as_ptr(value).as_ptr().cast()
}

/// Borrow a `CFRetained` as a raw `*mut c_void` for the C API.
fn cf_mut_ptr<T: Type>(value: &CFRetained<T>) -> *mut c_void {
    CFRetained::as_ptr(value).as_ptr().cast()
}
