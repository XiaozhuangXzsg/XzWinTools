use xz_core::WallpaperPalette;

const SAMPLE_EDGE: u32 = 64;

#[derive(Clone, Copy, Default)]
struct HueBucket {
    weight: u32,
    rgb_sum: [u32; 3],
}

/// Extracts a palette from tightly packed BGRA pixels.
pub fn derive_palette_from_bgra(bgra: &[u8], width: u32, height: u32) -> WallpaperPalette {
    let mut palette = WallpaperPalette::default();
    let pixels = bgra.as_chunks::<4>().0;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > pixels.len() as u64 {
        return palette;
    }

    let mut buckets = [HueBucket::default(); 36];
    let columns = width.min(SAMPLE_EDGE);
    let rows = height.min(SAMPLE_EDGE);
    // Walk the centers of a bounded grid so the sample covers the whole image.
    let sample = |i, count, length| {
        (u64::from(2 * i + 1) * u64::from(length) / u64::from(2 * count)) as usize
    };
    for row in 0..rows {
        let offset = sample(row, rows, height) * width as usize;
        for column in 0..columns {
            let [b, g, r, alpha] = pixels[offset + sample(column, columns, width)];
            let rgb = [r, g, b];
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let chroma = max - min;
            if alpha < 128 || max < 32 || min > 223 || chroma < 20 {
                continue;
            }
            let index = ((hue(rgb, max, chroma) + 5.0) as usize / 10) % buckets.len();
            let bucket = &mut buckets[index];
            let weight = u32::from(chroma) * u32::from(alpha) / 255;
            bucket.weight += weight;
            for (sum, channel) in bucket.rgb_sum.iter_mut().zip(rgb) {
                *sum += u32::from(channel) * weight;
            }
        }
    }

    let Some(bucket) = buckets
        .iter()
        .filter(|b| b.weight > 0)
        .max_by_key(|b| b.weight)
    else {
        return palette;
    };
    let seed = bucket
        .rgb_sum
        .map(|sum| ((sum + bucket.weight / 2) / bucket.weight) as u8);
    let [r, g, b] = seed;
    let max = r.max(g).max(b);
    let hue = hue(seed, max, max - r.min(g).min(b));
    let dark = blend_seed(palette.tint_dark_rgb, seed, 0.09);
    let light = blend_seed(palette.tint_light_rgb, seed, 0.07);
    palette.source_rgb = pack_rgb(seed);
    palette.brand_dark_rgb = legible_accent(hue, dark, true);
    palette.brand_light_rgb = legible_accent(hue, light, false);
    palette.tint_dark_rgb = pack_rgb(dark);
    palette.tint_light_rgb = pack_rgb(light);
    palette
}

fn hue([r, g, b]: [u8; 3], max: u8, chroma: u8) -> f32 {
    let [red, green, blue] = [r, g, b].map(f32::from);
    let delta = f32::from(chroma);
    let sector = if max == r {
        (green - blue) / delta
    } else if max == g {
        2.0 + (blue - red) / delta
    } else {
        4.0 + (red - green) / delta
    };
    (60.0 * sector).rem_euclid(360.0)
}

fn tone_rgb(hue: f32, saturation: f32, lightness: f32) -> [u8; 3] {
    // HSL channel offsets retain the seed hue as the contrast adjustment changes lightness.
    let amplitude = saturation * lightness.min(1.0 - lightness);
    [0.0, 8.0, 4.0].map(|offset| {
        let k = (offset + hue / 30.0) % 12.0;
        (255.0 * (lightness - amplitude * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0))).round() as u8
    })
}

fn unpack_rgb(rgb: u32) -> [u8; 3] {
    [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]
}

fn pack_rgb([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

fn blend_seed(base: u32, seed: [u8; 3], amount: f32) -> [u8; 3] {
    let [r, g, b] = unpack_rgb(base);
    let mix =
        |base, seed| (f32::from(base) * (1.0 - amount) + f32::from(seed) * amount).round() as u8;
    [mix(r, seed[0]), mix(g, seed[1]), mix(b, seed[2])]
}

fn relative_luminance(rgb: [u8; 3]) -> f32 {
    let [r, g, b] = rgb.map(|value| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn legible_accent(hue: f32, tint: [u8; 3], dark: bool) -> u32 {
    let base = relative_luminance(tint) + 0.05;
    let (mut tone, step): (f32, f32) = if dark { (0.78, 0.01) } else { (0.38, -0.01) };
    let mut best_rgb = tone_rgb(hue, 0.80, tone);
    for _ in 0..101 {
        let rgb = tone_rgb(hue, 0.80, tone);
        best_rgb = rgb;
        let accent = relative_luminance(rgb) + 0.05;
        if (if dark { accent / base } else { base / accent }) >= 4.5 {
            return pack_rgb(rgb);
        }
        let next = (tone + step).clamp(0.0, 1.0);
        if (next - tone).abs() < f32::EPSILON {
            break;
        }
        tone = next;
    }
    pack_rgb(best_rgb)
}

const WALLPAPER_FALLBACK_STAMP: u64 = 1;

/// Samples the current user wallpaper, or returns the canonical palette when unavailable.
pub fn sample_current_wallpaper() -> WallpaperPalette {
    sample_wallpaper_if_changed(0).unwrap_or_default()
}

/// Checks file identity before decoding the wallpaper again.
pub fn sample_wallpaper_if_changed(last_stamp: u64) -> Option<WallpaperPalette> {
    #[cfg(windows)]
    if let Some((path, stamp)) = native::current_wallpaper() {
        let safe_stamp = if stamp == 0 || stamp == WALLPAPER_FALLBACK_STAMP {
            stamp.wrapping_add(2)
        } else {
            stamp
        };
        if safe_stamp == last_stamp {
            return None;
        }
        return Some(
            native::decode_palette(&path, safe_stamp).unwrap_or_else(|| WallpaperPalette {
                wallpaper_stamp: safe_stamp,
                ..WallpaperPalette::default()
            }),
        );
    }

    if last_stamp == WALLPAPER_FALLBACK_STAMP {
        return None;
    }
    Some(WallpaperPalette {
        wallpaper_stamp: WALLPAPER_FALLBACK_STAMP,
        ..WallpaperPalette::default()
    })
}

#[cfg(windows)]
mod native {
    use super::{derive_palette_from_bgra, WallpaperPalette, SAMPLE_EDGE};
    use std::{
        ffi::OsString,
        hash::{DefaultHasher, Hash, Hasher},
        os::windows::ffi::{OsStrExt, OsStringExt},
        path::{Path, PathBuf},
        ptr,
    };
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{GENERIC_READ, MAX_PATH},
            Graphics::Imaging::{
                CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
                WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
                WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
            },
            System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
            UI::WindowsAndMessaging::{
                SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
            },
        },
    };

    pub(super) fn current_wallpaper() -> Option<(PathBuf, u64)> {
        let mut path = [0u16; MAX_PATH as usize];
        unsafe {
            SystemParametersInfoW(
                SPI_GETDESKWALLPAPER,
                path.len() as u32,
                Some(path.as_mut_ptr().cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
            )
        }
        .ok()?;
        let end = path.iter().position(|&unit| unit == 0)?;
        if end == 0 {
            return None;
        }
        let path = PathBuf::from(OsString::from_wide(&path[..end]));
        let metadata = path.metadata().ok()?;
        if !metadata.is_file() {
            return None;
        }
        let mut hasher = DefaultHasher::new();
        path.hash(&mut hasher);
        metadata.len().hash(&mut hasher);
        metadata.modified().ok()?.hash(&mut hasher);
        Some((path, hasher.finish().max(1)))
    }

    pub(super) fn decode_palette(path: &Path, stamp: u64) -> Option<WallpaperPalette> {
        let _apartment = crate::Apartment::enter().ok()?;
        let filename: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let decoder = factory
                .CreateDecoderFromFilename(
                    PCWSTR(filename.as_ptr()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height).ok()?;
            if width == 0 || height == 0 {
                return None;
            }
            let longest = u64::from(width.max(height));
            let scaled =
                |length| (u64::from(length) * u64::from(SAMPLE_EDGE) / longest).max(1) as u32;
            let scaler = factory.CreateBitmapScaler().ok()?;
            if longest > u64::from(SAMPLE_EDGE) {
                (width, height) = (scaled(width), scaled(height));
            }
            scaler
                .Initialize(&frame, width, height, WICBitmapInterpolationModeFant)
                .ok()?;
            let converter = factory.CreateFormatConverter().ok()?;
            converter
                .Initialize(
                    &scaler,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            let mut bgra = [0; (SAMPLE_EDGE * SAMPLE_EDGE * 4) as usize];
            converter
                .CopyPixels(
                    ptr::null(),
                    width * 4,
                    &mut bgra[..(width * height * 4) as usize],
                )
                .ok()?;
            Some(WallpaperPalette {
                wallpaper_stamp: stamp,
                ..derive_palette_from_bgra(&bgra, width, height)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vivid_blue_wins_over_low_chroma_and_ignored_pixels() {
        let pixels = [
            [240, 155, 29, 255],
            [120, 130, 140, 255],
            [120, 130, 140, 255],
            [3, 210, 240, 0],
            [0, 0, 12, 255],
            [255, 255, 243, 255],
        ];
        let palette = derive_palette_from_bgra(pixels.as_flattened(), 3, 2);
        assert_eq!(palette.source_rgb, 0x1D9BF0);
        assert!(palette.tint_dark_rgb & 0xFF > 48);
        assert!(palette.tint_light_rgb >> 16 < 221);
    }

    #[test]
    fn warm_amber_wins_the_chroma_weighted_hue_vote() {
        let pixels = [
            [16, 160, 240, 255],
            [16, 160, 240, 255],
            [150, 120, 100, 255],
            [154, 124, 104, 255],
            [158, 128, 108, 255],
        ];
        let palette = derive_palette_from_bgra(pixels.as_flattened(), 5, 1);
        assert_eq!(palette.source_rgb, 0xF0A010);
        assert!(palette.tint_dark_rgb >> 16 > 30);
        assert!(palette.tint_light_rgb & 0xFF < 237);
    }

    #[test]
    fn monochrome_images_use_the_canonical_palette() {
        let pixels = [[5, 5, 5, 255], [125, 125, 125, 255], [250, 250, 250, 255]];
        assert_eq!(
            derive_palette_from_bgra(pixels.as_flattened(), 3, 1),
            WallpaperPalette::default()
        );
    }

    #[test]
    fn empty_or_incomplete_images_use_the_canonical_palette() {
        for (pixels, width, height) in [
            (&[][..], 0, 0),
            (&[][..], u32::MAX, u32::MAX),
            (&[240, 155, 29, 255][..], 2, 2),
        ] {
            assert_eq!(
                derive_palette_from_bgra(pixels, width, height),
                WallpaperPalette::default()
            );
        }
    }

    #[test]
    fn accent_contrast_is_at_least_four_and_a_half_across_hues() {
        for hue in (0..360).step_by(5) {
            let [r, g, b] = tone_rgb(hue as f32, 0.9, 0.55);
            let palette = derive_palette_from_bgra(&[b, g, r, 255], 1, 1);
            let luminance = |rgb| relative_luminance(unpack_rgb(rgb));
            let dark = (luminance(palette.brand_dark_rgb) + 0.05)
                / (luminance(palette.tint_dark_rgb) + 0.05);
            let light = (luminance(palette.tint_light_rgb) + 0.05)
                / (luminance(palette.brand_light_rgb) + 0.05);
            assert!(dark >= 4.5, "dark contrast at {hue}°: {dark}");
            assert!(light >= 4.5, "light contrast at {hue}°: {light}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn wic_decodes_and_downscales_a_wallpaper_file() {
        let path =
            std::env::temp_dir().join(format!("xz-wallpaper-{}-琉璃.bmp", std::process::id()));
        let (width, height) = (128u32, 32u32);
        let size = width * height * 3;
        let mut bmp = vec![0; 54];
        bmp[..2].copy_from_slice(b"BM");
        bmp[2..6].copy_from_slice(&(size + 54).to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&width.to_le_bytes());
        bmp[22..26].copy_from_slice(&height.to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        bmp[34..38].copy_from_slice(&size.to_le_bytes());
        bmp.extend([16, 160, 240].repeat((width * height) as usize));

        std::fs::write(&path, bmp).unwrap();
        let palette = native::decode_palette(&path, 42);
        std::fs::remove_file(&path).unwrap();
        let palette = palette.expect("WIC decodes a 24-bit BMP into 32-bit BGRA");
        assert_eq!(palette.source_rgb, 0xF0A010);
        assert_eq!(palette.wallpaper_stamp, 42);
    }
}

#[cfg(test)]
#[test]
fn extreme_tints_reach_contrast_or_the_tone_limit() {
    let black = [0; 3];
    let white = [255; 3];
    assert_eq!(legible_accent(210.0, black, false), pack_rgb(black));
    assert_eq!(legible_accent(210.0, white, true), pack_rgb(white));
    let light = unpack_rgb(legible_accent(210.0, black, true));
    let dark = unpack_rgb(legible_accent(210.0, white, false));
    assert!((relative_luminance(light) + 0.05) / 0.05 >= 4.5);
    assert!(1.05 / (relative_luminance(dark) + 0.05) >= 4.5);
}

#[cfg(test)]
#[test]
fn wallpaper_fallback_stamp_is_stable() {
    assert_eq!(WALLPAPER_FALLBACK_STAMP, 1);
    #[cfg(not(windows))]
    {
        let first = sample_wallpaper_if_changed(0).unwrap();
        assert_eq!(first.wallpaper_stamp, WALLPAPER_FALLBACK_STAMP);
        assert!(sample_wallpaper_if_changed(first.wallpaper_stamp).is_none());
    }
}
