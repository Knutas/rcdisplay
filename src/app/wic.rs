/// Image decoding via the Windows Imaging Component (WIC).
///
/// WIC routes JPEG through the system's libjpeg-turbo-based codec (5-10× faster than
/// pure-Rust jpeg-decoder) and handles AVIF natively on Windows 10 Build 19041+.
use anyhow::{Result, anyhow};
use eframe::egui::{Color32, ColorImage};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmapScaler, IWICFormatConverter,
    IWICImagingFactory, IWICStream, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};

/// Returns true if the byte slice looks like an AVIF file.
/// AVIF uses the ISO Base Media File Format (ISOBMFF): the first box is `ftyp`
/// and the brand is `avif`, `avis`, or `msf1`.
pub(super) fn is_avif(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }

    let ftyp = &bytes[4..8];
    let brand = &bytes[8..12];

    ftyp == b"ftyp"
        && (brand == b"avif" || brand == b"avis" || brand == b"msf1" || brand == b"mif1")
}

/// Decode any image format using Windows Imaging Component, returning a `ColorImage` directly.
/// `max_size` caps the output dimensions — WIC triggers JPEG DCT-level downscaling
/// (1/2, 1/4, 1/8) automatically, making large scans decode proportionally faster.
/// Returns `(image, [native_w, native_h])` so callers can display the true resolution.
pub(super) fn decode(bytes: &[u8], max_size: [u32; 2]) -> Result<(ColorImage, [u32; 2])> {
    // SAFETY: every call below is a WIC/COM call on interface pointers created in this block,
    // after COM is initialised on this thread. `bytes` is only borrowed by the stream, and
    // outlives it because the stream is dropped before this function returns. The pixel
    // buffer is sized from the stride and height WIC reported, so `CopyPixels` stays within it.
    unsafe {
        // Already being initialised is not an error; any other failure is reported
        // here since CoCreateInstance would only say the factory could not be created.
        if let Err(e) = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() {
            eprintln!("Failed to initialise COM for WIC: {e}");
        }

        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| anyhow!("Failed to create WIC factory: {e}"))?;

        // Load bytes into a WIC stream.
        let wic_stream: IWICStream = factory
            .CreateStream()
            .map_err(|e| anyhow!("Failed to create WIC stream: {e}"))?;

        wic_stream
            .InitializeFromMemory(bytes)
            .map_err(|e| anyhow!("Failed to initialise WIC stream from memory: {e}"))?;

        // Decode the image. WIC selects the right codec based on the file content.
        let decoder = factory
            .CreateDecoderFromStream(
                &wic_stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| {
                if is_avif(bytes) {
                    anyhow!(
                        "Could not decode this AVIF file via WIC ({e}).\n\
                         Install the 'HEIF Image Extensions' from the Microsoft Store:\n\
                         winget install 9PMMSR1CGPWG"
                    )
                } else {
                    anyhow!("Failed to decode image via WIC: {e}")
                }
            })?;

        let frame = decoder
            .GetFrame(0)
            .map_err(|e| anyhow!("Failed to get first frame: {e}"))?;

        // Get native dimensions so we know whether scaling is needed.
        let mut native_w = 0u32;
        let mut native_h = 0u32;
        frame
            .GetSize(&raw mut native_w, &raw mut native_h)
            .map_err(|e| anyhow!("Failed to get frame dimensions: {e}"))?;
        let (target_w, target_h) = fit_in(native_w, native_h, max_size[0], max_size[1]);
        let needs_scale = target_w < native_w || target_h < native_h;

        let converter: IWICFormatConverter = factory
            .CreateFormatConverter()
            .map_err(|e| anyhow!("Failed to create WIC format converter: {e}"))?;

        if is_avif(bytes) {
            // Force full AV1 pipeline — direct CopyPixels from frame can fail with
            // MF_E_TRANSFORM_NOT_FOUND (0xC00D5212) when the YUV→RGB MFT is missing.
            let bitmap = factory
                .CreateBitmapFromSource(&frame, WICBitmapCacheOnLoad)
                .map_err(|e| {
                    anyhow!(
                        "Could not decode the AV1 stream in this AVIF file ({e}).\n\
                        Install the 'AV1 Video Extension' from the Microsoft Store:\n\
                        winget install 9MVZQVXJBQ9V"
                    )
                })?;
            if needs_scale {
                let scaler: IWICBitmapScaler = factory
                    .CreateBitmapScaler()
                    .map_err(|e| anyhow!("Failed to create WIC scaler: {e}"))?;
                scaler
                    .Initialize(&bitmap, target_w, target_h, WICBitmapInterpolationModeFant)
                    .map_err(|e| anyhow!("Failed to initialise WIC scaler: {e}"))?;
                converter.Initialize(
                    &scaler,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeMedianCut,
                )
            } else {
                converter.Initialize(
                    &bitmap,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeMedianCut,
                )
            }
        } else if needs_scale {
            let scaler: IWICBitmapScaler = factory
                .CreateBitmapScaler()
                .map_err(|e| anyhow!("Failed to create WIC scaler: {e}"))?;
            scaler
                .Initialize(&frame, target_w, target_h, WICBitmapInterpolationModeFant)
                .map_err(|e| anyhow!("Failed to initialise WIC scaler: {e}"))?;
            converter.Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )
        } else {
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )
        }
        .map_err(|e| anyhow!("Failed to initialise format converter: {e}"))?;

        let mut width = 0u32;
        let mut height = 0u32;
        converter
            .GetSize(&raw mut width, &raw mut height)
            .map_err(|e| anyhow!("Failed to get image dimensions: {e}"))?;

        let stride = width
            .checked_mul(4)
            .ok_or_else(|| anyhow!("Image is too wide to decode ({width} px)"))?;
        // WIC takes the buffer size as a u32, so it also bounds the allocation.
        let buffer_size = stride
            .checked_mul(height)
            .ok_or_else(|| anyhow!("Image is too large to decode ({width} × {height} px)"))?;
        let mut buffer = vec![0u8; buffer_size as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut buffer)
            .map_err(|e| anyhow!("Failed to copy WIC pixel data: {e}"))?;

        // WIC delivers BGRA; reorder the channels while building the pixels in a single pass.
        let (bgra, _) = buffer.as_chunks::<4>();
        let pixels = bgra
            .iter()
            .map(|&[b, g, r, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
            .collect();

        Ok((
            ColorImage::new([width as usize, height as usize], pixels),
            [native_w, native_h],
        ))
    }
}

/// Returns the largest size that fits within `max` while preserving the aspect ratio.
/// Returns native size unchanged if it already fits.
pub(super) fn fit_in(native_w: u32, native_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if native_w <= max_w && native_h <= max_h {
        return (native_w, native_h);
    }

    let scale =
        (f64::from(max_w) / f64::from(native_w)).min(f64::from(max_h) / f64::from(native_h));
    let w = ((f64::from(native_w) * scale).round() as u32).max(1);
    let h = ((f64::from(native_h) * scale).round() as u32).max(1);

    (w, h)
}
