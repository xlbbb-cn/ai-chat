//! Image compression at the LLM request boundary.
//!
//! Every image the user sends — a pasted screenshot, an `@image` mention, a
//! `file` part that [`crate::llm_client::normalize_content_parts`] turned into
//! an `image_url` — travels to the provider as a base64 data URL inside the
//! request body. A 12 MP phone photo is ~4 MB once base64-encoded, and it is
//! paid again on every round of the turn (the transcript, and therefore the
//! body, is rebuilt from scratch each round). Compressing the parts once,
//! right before the body leaves the process, is the only place where the
//! transcript itself stays untouched.
//!
//! The values that matter are quality, not codec choice: at a quality where a
//! photo is indistinguishable from the source at 100% zoom (JPEG q≈88), plus a
//! downscale to a longest edge of 1600 px, an ordinary screenshot or photo
//! shrinks 5–20× while a vision model sees what it needs. Quality below ~75 is
//! where text in screenshots starts to smear, so the frontend slider stops at
//! 40 and the default sits well above it.
//!
//! Rules, all of them enforced here:
//!
//! 1. Only `data:image/…;base64,…` parts are touched. A remote URL, an
//!    `attachment://` reference or a text part is left exactly as it was.
//! 2. Opaque images are re-encoded as JPEG at [`Settings::quality`]; images
//!    with real transparency stay PNG (lossless) and only get downscaled, so
//!    cut-outs never turn black.
//! 3. A camera's EXIF orientation is baked into the pixels first: the
//!    re-encode drops metadata, and a portrait phone photo must not reach the
//!    model lying on its side.
//! 4. A payload that does not decode, or one smaller than
//!    [`MIN_SOURCE_BYTES`], is left alone — compression cannot buy anything
//!    there.
//! 5. The result must be at least [`KEEP_GAIN_PERCENT`]% smaller than the
//!    source, otherwise the original stays. Compression never inflates the
//!    request, and an already-optimal image is not degraded for nothing.
//! 6. The original bytes are the source of truth: the stored message is never
//!    rewritten, so every request compresses from the pristine image (no
//!    generational quality loss) and the UI keeps showing the original.
//!
//! The work is memoised in a small process-wide cache keyed by the source
//! payload hash + settings, because the same image rides along in every round
//! of the turn and in every later request of the session.

use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ColorType, DynamicImage, ExtendedColorType, ImageEncoder};
use serde_json::Value;

/// Default JPEG quality: the point where a photo is indistinguishable from the
/// source at 100% zoom, and text stays crisp in screenshots.
const DEFAULT_QUALITY: u8 = 88;
/// Default longest edge, in pixels, for a request image.
///
/// GPT-4o/Claude-class vision encoders see a 1024–1568 px image; beyond that
/// the extra pixels are resampled anyway, so 1600 keeps detail for OCR and
/// charts without paying for a 12 MP body.
const DEFAULT_MAX_DIMENSION: u32 = 1600;

/// Lower bound the UI slider can reach — below this, screenshot text smears.
pub const MIN_QUALITY: u8 = 40;
/// Upper bound: the default is already near-transparent, and a data URL has to
/// stay small enough that compression is worth the CPU.
pub const MAX_QUALITY: u8 = 95;
/// Smallest longest edge the config accepts.
pub const MIN_MAX_DIMENSION: u32 = 320;
/// Largest longest edge the config accepts (a 4096 px edge still decodes to
/// ~16 MP, which is the top of what a vision encoder can use).
pub const MAX_MAX_DIMENSION: u32 = 4096;

/// Below this decoded size a payload is sent as it is: re-encoding a 6 KB
/// thumbnail only risks quality for a gain the base64 envelope already hides.
const MIN_SOURCE_BYTES: usize = 8 * 1024;

/// Minimum saving, in percent, for the compressed payload to replace the
/// original. Keeps noise (a re-encode that is not actually smaller) out.
const KEEP_GAIN_PERCENT: usize = 3;

/// Budget of the compressed-payload cache, in bytes of base64 text.
const CACHE_BUDGET_BYTES: usize = 64 * 1024 * 1024;

/// `serde` default for [`crate::AppConfig::image_compression_quality`].
pub fn default_quality() -> u8 {
    DEFAULT_QUALITY
}

/// `serde` default for [`crate::AppConfig::image_compression_max_dimension`].
pub fn default_max_dimension() -> u32 {
    DEFAULT_MAX_DIMENSION
}

/// What compression to apply to a request, derived from `AppConfig`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Master switch (`image_compression_enabled`).
    pub enabled: bool,
    /// JPEG quality, 1–100 (`image_compression_quality`).
    pub quality: u8,
    /// Longest edge the image is downscaled to (`image_compression_max_dimension`).
    pub max_dimension: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            quality: DEFAULT_QUALITY,
            max_dimension: DEFAULT_MAX_DIMENSION,
        }
    }
}

impl Settings {
    /// Read the settings out of the live config, clamped to the accepted range.
    pub fn from_config(config: &crate::AppConfig) -> Self {
        Self {
            enabled: config.image_compression_enabled,
            quality: config.image_compression_quality,
            max_dimension: config.image_compression_max_dimension,
        }
        .normalized()
    }

    /// Clamp every field into the range the UI exposes, so a hand-edited
    /// `config.json` cannot ask for q=100 on a 8000 px edge.
    pub fn normalized(self) -> Self {
        Self {
            enabled: self.enabled,
            quality: self.quality.clamp(MIN_QUALITY, MAX_QUALITY),
            max_dimension: self
                .max_dimension
                .clamp(MIN_MAX_DIMENSION, MAX_MAX_DIMENSION),
        }
    }
}

/// Compress every `data:image/…` part of an OpenAI-shaped request body in place.
///
/// Called right after [`crate::llm_client::normalize_content_parts`] at the
/// single streaming choke point, so the main agent, sub-agents, the evolution
/// maintenance pass and the completion calls are all covered. A no-op when
/// compression is off or the body carries no image part.
pub fn compress_request_images(req_body: &mut Value, settings: Settings) {
    let settings = settings.normalized();
    if !settings.enabled {
        return;
    }
    let Some(messages) = req_body.get_mut("messages").and_then(Value::as_array_mut) else {
        return;
    };
    for message in messages.iter_mut() {
        let Some(parts) = message.get_mut("content").and_then(Value::as_array_mut) else {
            continue;
        };
        for part in parts.iter_mut() {
            // The borrow of `part` ends with this block, so the write below is
            // allowed — and the source string is never cloned.
            let compressed = {
                let Some(url) = part
                    .get("image_url")
                    .and_then(|image| image.get("url"))
                    .and_then(Value::as_str)
                else {
                    continue;
                };
                if !is_image_data_url(url) {
                    continue;
                }
                compress_data_url(url, settings)
            };
            if let Some(compressed) = compressed {
                // Only the `url` field is rewritten: providers read the extra
                // keys of the `image_url` object (`detail`) and they must
                // survive the rewrite.
                if let Some(image) = part.get_mut("image_url").and_then(Value::as_object_mut) {
                    image.insert("url".to_string(), Value::String(compressed.to_string()));
                }
            }
        }
    }
}

/// `true` for an inline base64 image payload (`data:image/png;base64,…`).
///
/// A percent-encoded data URL or an `https://` URL is not ours to rewrite.
fn is_image_data_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("data:image/") else {
        return false;
    };
    let Some((meta, payload)) = rest.split_once(',') else {
        return false;
    };
    meta.contains(";base64") && !payload.is_empty()
}

/// Compress one `data:` URL, or `None` when the original should be kept.
fn compress_data_url(url: &str, settings: Settings) -> Option<String> {
    let (meta, payload) = url.split_once(',')?;
    if !meta.contains(";base64") {
        return None;
    }
    // base64 inflates by 3/4: reject a payload that cannot clear the floor
    // before paying for the decode.
    if payload.len() * 3 / 4 < MIN_SOURCE_BYTES {
        return None;
    }
    let bytes = BASE64.decode(payload.trim()).ok()?;
    if bytes.len() < MIN_SOURCE_BYTES {
        return None;
    }
    let key = cache_key(&bytes, settings);
    if let Some(hit) = with_cache(|cache| cache.get(key)) {
        return Some(hit.to_string());
    }
    let (mime, encoded) = encode(&bytes, settings)?;
    if encoded.len() * 100 > bytes.len() * (100 - KEEP_GAIN_PERCENT) {
        return None;
    }
    let out: Arc<str> = Arc::from(format!("data:{mime};base64,{}", BASE64.encode(&encoded)));
    let cost = out.len();
    with_cache(|cache| cache.put(key, out.clone(), cost));
    Some(out.to_string())
}

/// Downscale, then re-encode: JPEG for opaque images, PNG for transparency.
fn encode(bytes: &[u8], settings: Settings) -> Option<(&'static str, Vec<u8>)> {
    let image = image::load_from_memory(bytes).ok()?;
    // The camera's EXIF orientation rotates the *view*, not the pixels, and a
    // JPEG re-encode drops the tag — so without this a portrait phone photo
    // would reach the model lying on its side.
    let image = apply_orientation(image, exif_orientation(bytes));
    let image = downscale(image, settings.max_dimension);
    if image.width() == 0 || image.height() == 0 {
        return None;
    }
    if has_transparency(&image) {
        encode_png(&image)
    } else {
        encode_jpeg(&image, settings.quality)
    }
}

/// Rotate/flip a decoded image into its display orientation (EXIF 1–8).
///
/// The mapping is the EXIF table read as "what the stored pixels need to look
/// right": 6 → 90° clockwise, 5 its transpose, 7 the transverse, 8 → 90°
/// counter-clockwise, 3 a half turn, 2/4 the mirrors. Anything else (1, or a
/// value we cannot read) is returned untouched.
fn apply_orientation(image: DynamicImage, orientation: u8) -> DynamicImage {
    match orientation {
        2 => image.fliph(),
        3 => image.rotate180(),
        4 => image.flipv(),
        5 => image.rotate90().fliph(),
        6 => image.rotate90(),
        7 => image.rotate90().flipv(),
        8 => image.rotate270(),
        _ => image,
    }
}

/// EXIF orientation of a payload, 1 (upright) when it carries none.
///
/// Only JPEG is read: that is the format cameras write the tag in, and it is
/// the one a re-encode would silently lose. A PNG `eXIf` chunk exists but is
/// vanishingly rare, and its absence simply means "upright".
fn exif_orientation(bytes: &[u8]) -> u8 {
    // A JPEG is a run of `FF <marker> <len:u16> <payload>` segments; APP1 is
    // where EXIF lives, and the scan (0xDA) ends the metadata.
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return 1;
    }
    let mut offset = 2;
    while offset + 4 <= bytes.len() {
        if bytes[offset] != 0xFF {
            return 1;
        }
        let marker = bytes[offset + 1];
        // Standalone markers carry no length field.
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            offset += 2;
            continue;
        }
        if marker == 0xDA || marker == 0xD9 {
            return 1;
        }
        let length = usize::from(u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]));
        if length < 2 {
            return 1;
        }
        let payload_start = offset + 4;
        let segment_end = offset + 2 + length;
        if segment_end > bytes.len() {
            return 1;
        }
        if marker == 0xE1 {
            let segment = &bytes[payload_start..segment_end];
            if let Some(tiff) = segment.strip_prefix(b"Exif\0\0") {
                return tiff_orientation(tiff).unwrap_or(1);
            }
        }
        offset = segment_end;
    }
    1
}

/// The orientation tag (0x0112) of a TIFF header, as EXIF carries it.
fn tiff_orientation(tiff: &[u8]) -> Option<u8> {
    let little_endian = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let bytes = tiff.get(at..at + 2)?;
        let pair = [bytes[0], bytes[1]];
        Some(if little_endian {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let bytes = tiff.get(at..at + 4)?;
        let quad = [bytes[0], bytes[1], bytes[2], bytes[3]];
        Some(if little_endian {
            u32::from_le_bytes(quad)
        } else {
            u32::from_be_bytes(quad)
        })
    };
    if u16_at(2)? != 0x2A {
        return None;
    }
    let ifd = u32_at(4)? as usize;
    let entries = u16_at(ifd)? as usize;
    for entry in 0..entries {
        let at = ifd + 2 + entry * 12;
        if u16_at(at)? != 0x0112 {
            continue;
        }
        // Type 3 (SHORT), count 1: the value sits in the first two bytes of the
        // value field, whatever the endianness.
        let value = u16_at(at + 8)?;
        return u8::try_from(value)
            .ok()
            .filter(|value| (1..=8).contains(value));
    }
    None
}

/// Scale the image down until its longest edge fits `max_dimension`.
///
/// `resize_exact` recomputes both edges from one ratio, so the aspect ratio is
/// preserved; Lanczos3 keeps edges and text legible at the smaller size. An
/// image that already fits is returned untouched (no resampling at all).
fn downscale(image: DynamicImage, max_dimension: u32) -> DynamicImage {
    let (width, height) = (image.width(), image.height());
    let longest = width.max(height);
    if longest == 0 || longest <= max_dimension {
        return image;
    }
    let ratio = f64::from(max_dimension) / f64::from(longest);
    let target_width = ((f64::from(width) * ratio).round() as u32).max(1);
    let target_height = ((f64::from(height) * ratio).round() as u32).max(1);
    image.resize_exact(target_width, target_height, FilterType::Lanczos3)
}

/// `true` when the image carries real transparency.
///
/// Alpha values of 250–254 are what an editor round-trip leaves on an opaque
/// image; only a genuine cut-out (< 250 somewhere) forces the PNG path. The
/// scan is one pass over the alpha channel of a downscaled image, so it costs
/// nothing next to the encode itself.
fn has_transparency(image: &DynamicImage) -> bool {
    if !matches!(
        image.color(),
        ColorType::La8 | ColorType::La16 | ColorType::Rgba8 | ColorType::Rgba16
    ) {
        return false;
    }
    image.to_rgba8().pixels().any(|pixel| pixel.0[3] < 250)
}

fn encode_jpeg(image: &DynamicImage, quality: u8) -> Option<(&'static str, Vec<u8>)> {
    let rgb = image.to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ExtendedColorType::Rgb8,
        )
        .ok()?;
    Some(("image/jpeg", out))
}

fn encode_png(image: &DynamicImage) -> Option<(&'static str, Vec<u8>)> {
    let rgba = image.to_rgba8();
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(("image/png", out))
}

// ---------------------------------------------------------------------------
// Compressed-payload cache
// ---------------------------------------------------------------------------

/// Key of one compressed payload: the source bytes plus the settings that
/// produced them. A stable hasher with 64 bits of output — a collision would
/// cost one wrong payload, so the settings are mixed in as well, and the
/// source hash covers megabytes of distinct bytes.
fn cache_key(bytes: &[u8], settings: Settings) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    settings.quality.hash(&mut hasher);
    settings.max_dimension.hash(&mut hasher);
    hasher.finish()
}

/// FIFO cache of compressed data URLs, capped at [`CACHE_BUDGET_BYTES`].
#[derive(Default)]
struct Cache {
    entries: HashMap<u64, Arc<str>>,
    order: VecDeque<u64>,
    bytes: usize,
}

impl Cache {
    fn get(&self, key: u64) -> Option<Arc<str>> {
        self.entries.get(&key).cloned()
    }

    fn put(&mut self, key: u64, value: Arc<str>, cost: usize) {
        // A single payload larger than a quarter of the budget would evict
        // everything else on its own; such an image is compressed again rather
        // than cached.
        if cost > CACHE_BUDGET_BYTES / 4 {
            return;
        }
        if self.entries.insert(key, value).is_none() {
            self.order.push_back(key);
            self.bytes += cost;
        }
        while self.bytes > CACHE_BUDGET_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                self.bytes = 0;
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(entry.len());
            }
        }
    }
}

/// Process-wide cache. `None` until the first image arrives; a poisoned lock
/// (a panic while holding it) still yields a usable cache instead of failing
/// the request.
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn with_cache<R>(f: impl FnOnce(&mut Cache) -> R) -> R {
    let mut guard = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f(guard.get_or_insert_with(Cache::default))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    /// Deterministic noise: incompressible enough that the source payload is
    /// big and any real encode has to shrink it.
    fn noise(seed: u64, x: u32, y: u32) -> u64 {
        let mut value = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(x)).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            ^ (u64::from(y)).wrapping_mul(0x1656_67B1_9E37_79F9);
        value ^= value >> 29;
        value.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn opaque_image(width: u32, height: u32) -> RgbImage {
        RgbImage::from_fn(width, height, |x, y| {
            let value = noise(1, x, y);
            Rgb([
                (value & 0xFF) as u8,
                ((value >> 8) & 0xFF) as u8,
                ((value >> 16) & 0xFF) as u8,
            ])
        })
    }

    fn translucent_image(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            let value = noise(2, x, y);
            Rgba([
                (value & 0xFF) as u8,
                ((value >> 8) & 0xFF) as u8,
                ((value >> 16) & 0xFF) as u8,
                ((x % 64) * 4) as u8,
            ])
        })
    }

    fn png_data_url(image: &RgbaImage) -> String {
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes)
            .write_image(
                image.as_raw(),
                image.width(),
                image.height(),
                ExtendedColorType::Rgba8,
            )
            .expect("png encode");
        format!("data:image/png;base64,{}", BASE64.encode(&bytes))
    }

    fn jpeg_data_url(image: &RgbImage) -> String {
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 95)
            .write_image(
                image.as_raw(),
                image.width(),
                image.height(),
                ExtendedColorType::Rgb8,
            )
            .expect("jpeg encode");
        format!("data:image/jpeg;base64,{}", BASE64.encode(&bytes))
    }

    fn body_with(parts: Value) -> Value {
        serde_json::json!({
            "model": "test",
            "messages": [
                { "role": "system", "content": "be brief" },
                { "role": "user", "content": parts },
            ],
        })
    }

    fn decoded_len(data_url: &str) -> usize {
        let (_, payload) = data_url.split_once(',').expect("data url");
        BASE64.decode(payload).expect("base64").len()
    }

    #[test]
    fn disabled_settings_leave_the_body_untouched() {
        let source = png_data_url(&translucent_image(400, 300));
        let mut body = body_with(serde_json::json!([
            { "type": "text", "text": "look at this" },
            { "type": "image_url", "image_url": { "url": source } },
        ]));
        let before = body.clone();
        compress_request_images(
            &mut body,
            Settings {
                enabled: false,
                ..Settings::default()
            },
        );
        assert_eq!(body, before);
    }

    #[test]
    fn opaque_images_become_smaller_jpegs() {
        let source = jpeg_data_url(&opaque_image(1200, 900));
        let settings = Settings {
            enabled: true,
            quality: 80,
            max_dimension: 640,
        };
        let mut body = body_with(serde_json::json!([
            { "type": "text", "text": "what is this" },
            {
                "type": "image_url",
                "image_url": { "url": source.clone(), "detail": "high" },
            },
        ]));
        compress_request_images(&mut body, settings);

        let compressed = body["messages"][1]["content"][1]["image_url"]["url"]
            .as_str()
            .expect("url");
        assert!(
            compressed.starts_with("data:image/jpeg;base64,"),
            "opaque image must stay JPEG, got {}",
            &compressed[..32.min(compressed.len())]
        );
        assert!(
            decoded_len(compressed) * 100 <= decoded_len(&source) * 97,
            "expected a real saving: {} -> {}",
            decoded_len(&source),
            decoded_len(compressed)
        );
        // The extra keys of the part survive the rewrite.
        assert_eq!(
            body["messages"][1]["content"][1]["image_url"]["detail"],
            "high"
        );
        // The text part is untouched.
        assert_eq!(body["messages"][1]["content"][0]["text"], "what is this");

        // Round trip: the payload the provider receives is a real image of the
        // configured size.
        let (_, payload) = compressed.split_once(',').expect("data url");
        let decoded = image::load_from_memory(&BASE64.decode(payload).expect("base64"))
            .expect("decode compressed image");
        assert_eq!(decoded.width().max(decoded.height()), 640);
        assert_eq!(
            (decoded.width(), decoded.height()),
            (640, 480),
            "aspect ratio must survive the downscale"
        );
    }

    #[test]
    fn transparent_images_stay_png_and_keep_their_alpha() {
        let source = png_data_url(&translucent_image(1000, 700));
        let settings = Settings {
            enabled: true,
            quality: 88,
            max_dimension: 500,
        };
        let mut body = body_with(serde_json::json!([
            { "type": "image_url", "image_url": { "url": source.clone() } },
        ]));
        compress_request_images(&mut body, settings);

        let compressed = body["messages"][1]["content"][0]["image_url"]["url"]
            .as_str()
            .expect("url");
        assert!(compressed.starts_with("data:image/png;base64,"));
        assert!(decoded_len(compressed) < decoded_len(&source));

        let (_, payload) = compressed.split_once(',').expect("data url");
        let decoded = image::load_from_memory(&BASE64.decode(payload).expect("base64"))
            .expect("decode compressed image");
        assert_eq!((decoded.width(), decoded.height()), (500, 350));
        assert!(
            decoded.to_rgba8().pixels().any(|pixel| pixel.0[3] < 250),
            "transparency must be preserved"
        );
    }

    #[test]
    fn small_remote_and_undecodable_payloads_are_untouched() {
        // A tiny PNG: under MIN_SOURCE_BYTES, so not worth a re-encode.
        let tiny = png_data_url(&translucent_image(32, 32));
        assert!(
            decoded_len(&tiny) < MIN_SOURCE_BYTES,
            "fixture must stay under the compression floor"
        );
        // Over the size floor but not a decodable image: the decode fails and
        // the payload is sent as it arrived rather than dropped.
        let junk = format!(
            "data:image/png;base64,{}",
            BASE64.encode(vec![0x7Fu8; MIN_SOURCE_BYTES * 2])
        );
        let remote = "https://example.com/screenshot.png".to_string();
        let svg = format!(
            "data:image/svg+xml;base64,{}",
            BASE64.encode(b"<svg xmlns='http://www.w3.org/2000/svg'/>")
        );
        let attachment = "attachment://shot.png".to_string();

        let mut body = body_with(serde_json::json!([
            { "type": "text", "text": "no images here" },
            { "type": "image_url", "image_url": { "url": tiny } },
            { "type": "image_url", "image_url": { "url": remote } },
            { "type": "image_url", "image_url": { "url": svg } },
            { "type": "image_url", "image_url": { "url": attachment } },
            { "type": "image_url", "image_url": { "url": junk } },
        ]));
        let before = body.clone();
        compress_request_images(&mut body, Settings::default());
        assert_eq!(body, before);
    }

    #[test]
    fn repeated_payloads_are_memoised() {
        let source = jpeg_data_url(&opaque_image(600, 400));
        let settings = Settings::default();
        let first = compress_data_url(&source, settings).expect("compressed");
        let second = compress_data_url(&source, settings).expect("compressed");
        assert_eq!(first, second);
        // A different quality is a different cache key.
        let other = compress_data_url(
            &source,
            Settings {
                quality: 60,
                ..settings
            },
        )
        .expect("compressed");
        assert_ne!(first, other);
    }

    #[test]
    fn settings_are_clamped_to_the_exposed_range() {
        let settings = Settings {
            enabled: true,
            quality: 100,
            max_dimension: 8,
        }
        .normalized();
        assert_eq!(settings.quality, MAX_QUALITY);
        assert_eq!(settings.max_dimension, MIN_MAX_DIMENSION);

        let config = crate::AppConfig::default();
        assert!(Settings::from_config(&config).enabled);
        assert_eq!(Settings::from_config(&config).quality, DEFAULT_QUALITY);
    }

    /// A JPEG whose APP1 segment carries `orientation` as EXIF tag 0x0112.
    fn jpeg_with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II"); // little endian
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset
        tiff.extend_from_slice(&1u16.to_le_bytes()); // one entry
        tiff.extend_from_slice(&0x0112u16.to_le_bytes()); // Orientation
        tiff.extend_from_slice(&3u16.to_le_bytes()); // SHORT
        tiff.extend_from_slice(&1u32.to_le_bytes()); // count
        tiff.extend_from_slice(&orientation.to_le_bytes());
        tiff.extend_from_slice(&[0, 0]); // rest of the 4-byte value field
        tiff.extend_from_slice(&0u32.to_le_bytes()); // no next IFD

        let mut segment = Vec::new();
        segment.extend_from_slice(b"Exif\0\0");
        segment.extend_from_slice(&tiff);
        let length = (segment.len() + 2) as u16;

        let mut out = vec![0xFF, 0xD8];
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(&segment);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    #[test]
    fn each_exif_orientation_moves_the_pixels_where_the_spec_says() {
        // 3x2, every pixel encoding its own (column, row).
        let source = || {
            DynamicImage::ImageRgba8(RgbaImage::from_fn(3, 2, |x, y| {
                Rgba([x as u8, y as u8, 0, 255])
            }))
        };
        // EXIF orientation -> where a source pixel (column, row) ends up, and
        // the resulting size, straight from the spec's table.
        type Placement = fn(u32, u32) -> (u32, u32);
        let expected: &[(u8, Placement, (u32, u32))] = &[
            (1, |c, r| (c, r), (3, 2)),
            (2, |c, r| (2 - c, r), (3, 2)),
            (3, |c, r| (2 - c, 1 - r), (3, 2)),
            (4, |c, r| (c, 1 - r), (3, 2)),
            (5, |c, r| (r, c), (2, 3)),
            (6, |c, r| (1 - r, c), (2, 3)),
            (7, |c, r| (1 - r, 2 - c), (2, 3)),
            (8, |c, r| (r, 2 - c), (2, 3)),
        ];
        for (orientation, place, size) in expected {
            let oriented = apply_orientation(source(), *orientation);
            assert_eq!(
                (oriented.width(), oriented.height()),
                *size,
                "orientation {orientation} size"
            );
            let pixels = oriented.to_rgba8();
            for column in 0..3u32 {
                for row in 0..2u32 {
                    let (x, y) = place(column, row);
                    let pixel = pixels.get_pixel(x, y).0;
                    assert_eq!(
                        (pixel[0], pixel[1]),
                        (column as u8, row as u8),
                        "orientation {orientation}: source ({column},{row}) expected at ({x},{y})"
                    );
                }
            }
        }
    }

    #[test]
    fn a_rotated_phone_photo_reaches_the_model_upright() {
        let jpeg = jpeg_data_url(&opaque_image(400, 200));
        let (_, payload) = jpeg.split_once(',').expect("data url");
        let bytes = BASE64.decode(payload).expect("base64");
        assert_eq!(exif_orientation(&bytes), 1, "no EXIF means upright");

        // Orientation 6: the stored pixels need a 90° clockwise turn to be seen
        // the way the camera showed them.
        let rotated = jpeg_with_orientation(&bytes, 6);
        assert_eq!(exif_orientation(&rotated), 6);
        let source = format!("data:image/jpeg;base64,{}", BASE64.encode(&rotated));
        let compressed = compress_data_url(&source, Settings::default()).expect("compressed");

        let (_, payload) = compressed.split_once(',').expect("data url");
        let decoded = image::load_from_memory(&BASE64.decode(payload).expect("base64"))
            .expect("decode compressed image");
        assert_eq!(
            (decoded.width(), decoded.height()),
            (200, 400),
            "the re-encode must bake the camera's rotation into the pixels"
        );
    }
}
