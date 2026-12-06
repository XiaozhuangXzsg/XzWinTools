use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IconPixels {
    pub width: u32,
    pub height: u32,
    /// Premultiplied 32bpp BGRA (`GUID_WICPixelFormat32bppPBGRA`) ready for Direct2D `CreateBitmap`.
    pub bgra: Vec<u8>,
}

/// Extracts a square image thumbnail or the Windows Shell icon for a file or directory.
pub fn extract_shell_icon(path: &Path, is_dir: bool) -> Option<IconPixels> {
    #[cfg(windows)]
    return native::extract(path, is_dir);
    #[cfg(not(windows))]
    {
        let _ = (path, is_dir);
        None
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::Apartment;
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt, ptr};
    use windows::{
        core::{Result, PCWSTR},
        Win32::{
            Foundation::GENERIC_READ,
            Graphics::Imaging::{
                CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource,
                IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
                WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
            },
            Storage::FileSystem::{
                FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES,
            },
            System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
            UI::{
                Controls::{IImageList, ILD_TRANSPARENT},
                Shell::{
                    SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_FLAGS, SHGFI_ICON,
                    SHGFI_LARGEICON, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHIL_EXTRALARGE,
                },
                WindowsAndMessaging::{DestroyIcon, HICON},
            },
        },
    };

    const THUMBNAIL_SIZE: u32 = 64;
    const MAX_THUMBNAIL_FILE_BYTES: u64 = 8 * 1024 * 1024;

    pub(super) fn extract(path: &Path, is_dir: bool) -> Option<IconPixels> {
        let _apartment = Apartment::enter().ok()?;
        let factory: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
                .ok()?;
        let name = wide(path.as_os_str())?;
        let path_wide = PCWSTR(name.as_ptr());
        if !is_dir && can_thumbnail(path) {
            if let Some(pixels) = thumbnail(&factory, path_wide) {
                return Some(pixels);
            }
        }

        let extract_icon = |path, attributes, flags| {
            extra_large_icon(path, attributes, flags)
                .and_then(|icon| icon.pixels(&factory))
                .or_else(|| large_icon(path, attributes, flags)?.pixels(&factory))
        };
        extract_icon(path_wide, FILE_FLAGS_AND_ATTRIBUTES(0), SHGFI_FLAGS(0)).or_else(|| {
            let attributes = if is_dir {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                FILE_ATTRIBUTE_NORMAL
            };
            // For the attribute-only query the Shell needs only the filename's type.
            let name = wide(path.file_name().unwrap_or(path.as_os_str()))?;
            extract_icon(PCWSTR(name.as_ptr()), attributes, SHGFI_USEFILEATTRIBUTES)
        })
    }

    fn wide(name: &OsStr) -> Option<Vec<u16>> {
        let mut name: Vec<_> = name.encode_wide().collect();
        if name.is_empty() || name.contains(&0) {
            return None;
        }
        name.push(0);
        Some(name)
    }

    fn can_thumbnail(path: &Path) -> bool {
        path.extension()
            .and_then(OsStr::to_str)
            .is_some_and(|extension| {
                ["png", "jpg", "jpeg", "webp", "bmp", "ico", "gif"]
                    .iter()
                    .any(|candidate| extension.eq_ignore_ascii_case(candidate))
            })
            && path.metadata().is_ok_and(|metadata| {
                metadata.is_file() && metadata.len() <= MAX_THUMBNAIL_FILE_BYTES
            })
    }

    fn thumbnail(factory: &IWICImagingFactory, path: PCWSTR) -> Option<IconPixels> {
        // The decoder, frame, and transforms stay alive through CopyPixels.
        unsafe {
            let decoder = factory
                .CreateDecoderFromFilename(path, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height).ok()?;
            let side = width.min(height);
            if side == 0 {
                return None;
            }
            let rect = WICRect {
                X: ((width - side) / 2).try_into().ok()?,
                Y: ((height - side) / 2).try_into().ok()?,
                Width: side.try_into().ok()?,
                Height: side.try_into().ok()?,
            };
            let clipper = factory.CreateBitmapClipper().ok()?;
            clipper.Initialize(&frame, &rect).ok()?;
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(
                    &clipper,
                    THUMBNAIL_SIZE,
                    THUMBNAIL_SIZE,
                    WICBitmapInterpolationModeFant,
                )
                .ok()?;
            copy_pbgra(factory, &scaler)
        }
    }

    fn copy_pbgra(factory: &IWICImagingFactory, source: &IWICBitmapSource) -> Option<IconPixels> {
        unsafe {
            let converter = factory.CreateFormatConverter().ok()?;
            converter
                .Initialize(
                    source,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            let (mut width, mut height) = (0, 0);
            converter.GetSize(&mut width, &mut height).ok()?;
            let stride = width.checked_mul(4)?;
            let byte_count = stride.checked_mul(height)? as usize;
            if byte_count == 0 {
                return None;
            }
            let mut bgra = Vec::new();
            bgra.try_reserve_exact(byte_count).ok()?;
            bgra.resize(byte_count, 0);
            converter.CopyPixels(ptr::null(), stride, &mut bgra).ok()?;
            Some(IconPixels {
                width,
                height,
                bgra,
            })
        }
    }

    fn extra_large_icon(
        path: PCWSTR,
        attributes: FILE_FLAGS_AND_ATTRIBUTES,
        flags: SHGFI_FLAGS,
    ) -> Option<OwnedIcon> {
        let (info, success) = file_info(path, attributes, SHGFI_SYSICONINDEX | flags);
        if !success {
            return None;
        }
        let icon: Result<HICON> = unsafe {
            let list: IImageList = SHGetImageList(SHIL_EXTRALARGE as i32).ok()?;
            list.GetIcon(info.iIcon, ILD_TRANSPARENT.0)
        };
        OwnedIcon::new(icon.ok()?)
    }

    fn large_icon(
        path: PCWSTR,
        attributes: FILE_FLAGS_AND_ATTRIBUTES,
        flags: SHGFI_FLAGS,
    ) -> Option<OwnedIcon> {
        let (info, success) = file_info(path, attributes, SHGFI_ICON | SHGFI_LARGEICON | flags);
        let icon = OwnedIcon::new(info.hIcon)?;
        success.then_some(icon)
    }

    fn file_info(
        path: PCWSTR,
        attributes: FILE_FLAGS_AND_ATTRIBUTES,
        flags: SHGFI_FLAGS,
    ) -> (SHFILEINFOW, bool) {
        let mut info = SHFILEINFOW::default();
        let result = unsafe {
            SHGetFileInfoW(
                path,
                attributes,
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                flags,
            )
        };
        (info, result != 0)
    }

    struct OwnedIcon(HICON);

    impl OwnedIcon {
        fn new(icon: HICON) -> Option<Self> {
            (!icon.is_invalid()).then(|| Self(icon))
        }

        fn pixels(&self, factory: &IWICImagingFactory) -> Option<IconPixels> {
            let bitmap = unsafe { factory.CreateBitmapFromHICON(self.0) }.ok()?;
            copy_pbgra(factory, &bitmap)
        }
    }

    impl Drop for OwnedIcon {
        fn drop(&mut self) {
            let _ = unsafe { DestroyIcon(self.0) };
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "xz-shell-icon-{}-{nanos}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn assert_icon_pixels(icon: &IconPixels) {
        assert!(icon.width >= 32 && icon.height >= 32);
        assert_eq!(icon.bgra.len(), (icon.width * icon.height * 4) as usize);
        let (pixels, remainder) = icon.bgra.as_chunks::<4>();
        assert!(remainder.is_empty());
        assert!(pixels.iter().any(|pixel| pixel[3] > 0));
        assert!(pixels
            .iter()
            .all(|pixel| { pixel[..3].iter().all(|channel| *channel <= pixel[3]) }));
    }

    #[test]
    fn extracts_real_directory_icon() {
        let fixture = Fixture::new();
        let icon = extract_shell_icon(&fixture.0, true).unwrap();
        assert_icon_pixels(&icon);
    }

    #[test]
    fn extracts_real_text_file_icon() {
        let fixture = Fixture::new();
        let file = fixture.0.join("sample.txt");
        fs::write(&file, "text").unwrap();
        let icon = extract_shell_icon(&file, false).unwrap();
        assert_icon_pixels(&icon);
    }

    #[test]
    fn image_thumbnail_center_crops_and_premultiplies() {
        // Generated 4x2 RGBA PNG with blue borders and a translucent center square.
        const PNG: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x02, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x7f, 0xa8, 0x7d, 0x63, 0x00, 0x00, 0x00, 0x17, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0x60, 0x60, 0xf8, 0xff, 0xff, 0x44, 0x8a, 0x51, 0x03, 0x08, 0x83, 0xd8,
            0x0c, 0xe8, 0x02, 0x00, 0x00, 0xbd, 0x0f, 0x71, 0x05, 0xef, 0x23, 0x5c, 0x00, 0x00,
            0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        let fixture = Fixture::new();
        let file = fixture.0.join("sample.png");
        fs::write(&file, PNG).unwrap();
        let pixels = extract_shell_icon(&file, false).unwrap();
        assert_eq!((pixels.width, pixels.height), (64, 64));
        assert_icon_pixels(&pixels);
        assert!(pixels
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [25, 50, 100, 128]));
    }
}
