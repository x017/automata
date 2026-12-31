//! KTX2: the container compressed textures ship in.
//!
//! A `.ktx2` file is a small header (width, height, block format) and then
//! the mip levels as the GPU stores them. [`read`] turns one into a
//! [`CompressedImage`] without touching the pixels, and [`write`] makes one
//! back — which is what `automata-cli texture` does to a project's images.
//!
//! # Shipping a compressed texture
//!
//! The engine looks beside every image for its compressed variants, named
//! after the image and the family of GPUs they are for ([`variants`]):
//! `rock.bc.ktx2` holds BC1 or BC3 blocks, which desktop GPUs sample, and
//! `rock.etc2.ktx2` holds ETC2 RGB or ETC2 RGBA, which WebGL2 and Android do.
//! A device takes the first variant whose format it samples; the image itself
//! is only decoded for the editor's thumbnails and the mean-colour tests — a
//! shipped project can leave `rock.png` out entirely.
//!
//! Files the engine writes carry no data-format descriptor (the table some
//! tools put after the header to describe the channels): every reader that
//! keys on the file's Vulkan format ignores it, this one included, but a
//! strict validator will want a file from `toktx` instead.
//!
//! Basis-supercompressed files (`supercompressionScheme` 1 or 2: ETC1S and
//! UASTC) are refused by name rather than misread: they hold an entropy-coded
//! bitstream that has to be transcoded to blocks first, which the engine does
//! not do yet.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use automata_renderer::{BlockFormat, CompressedImage};

/// Parsed variants by path, with the file stamp they were parsed at.
type Cache = HashMap<PathBuf, (SystemTime, Result<Arc<CompressedImage>, String>)>;

/// The 12 bytes every KTX2 file starts with.
const IDENTIFIER: [u8; 12] = [
    0xAB, b'K', b'T', b'X', b' ', b'2', b'0', 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];

/// Bytes before the level index: the identifier and 17 header fields.
const HEADER: usize = 80;

/// Bytes of one level index entry (`byteOffset`, `byteLength`,
/// `uncompressedByteLength`).
const ENTRY: usize = 24;

/// The variant families [`variants`] looks for, best first: BC blocks, which
/// every desktop GPU samples, then ETC2 for WebGL2 and Android. A family's
/// format is the one its blocks were encoded in — BC1 or BC3, ETC2 RGB or
/// ETC2 RGBA — which the file's own header carries.
const FAMILIES: [&str; 2] = ["bc", "etc2"];

/// Reads a `.ktx2` file's blocks, mips and all.
///
/// # Errors
/// The bytes are not a KTX2 file, the file is supercompressed (see the
/// module docs), its format is not one the engine samples, or a level's
/// length disagrees with the size it claims.
pub fn read(bytes: &[u8]) -> Result<CompressedImage, String> {
    if bytes.len() < HEADER {
        return Err("not a KTX2 file (shorter than its header)".into());
    }
    if bytes[..12] != IDENTIFIER {
        return Err("not a KTX2 file".into());
    }
    let word = |at: usize| -> u32 {
        let mut raw = [0_u8; 4];
        raw.copy_from_slice(&bytes[at..at + 4]);
        u32::from_le_bytes(raw)
    };
    let long = |at: usize| -> u64 {
        let mut raw = [0_u8; 8];
        raw.copy_from_slice(&bytes[at..at + 8]);
        u64::from_le_bytes(raw)
    };
    let scheme = word(44);
    if scheme != 0 {
        let name = match scheme {
            1 => "Basis ETC1S",
            2 => "Basis UASTC",
            _ => "an unknown scheme",
        };
        return Err(format!(
            "KTX2 holds {name}, which has to be transcoded to blocks first"
        ));
    }
    let (format, srgb) = BlockFormat::from_vk(word(12)).ok_or_else(|| {
        format!(
            "KTX2 holds Vulkan format {}, which the engine cannot sample (BC1, BC3 and ETC2 only)",
            word(12)
        )
    })?;
    let (width, height) = (word(20), word(24));
    if width == 0 || height == 0 {
        return Err("KTX2 is not a 2D texture".into());
    }
    // A level count of 0 means one level (the spec's shorthand for "only the
    // largest").
    let level_count = word(40).max(1);
    let entries = HEADER + (level_count as usize) * ENTRY;
    if bytes.len() < entries {
        return Err("KTX2 is shorter than its level index".into());
    }
    let mut levels = Vec::with_capacity(level_count as usize);
    for level in 0..level_count as usize {
        let at = HEADER + level * ENTRY;
        let (offset, length) = (long(at), long(at + 8));
        // Level data starts on the format's block size: lcm(8, 4) for BC1,
        // lcm(16, 4) for BC3.
        if offset % u64::from(format.block_bytes()) != 0 {
            return Err(format!("KTX2 level {level} starts off a block boundary"));
        }
        let (start, end) = (
            usize::try_from(offset).map_err(|e| e.to_string())?,
            usize::try_from(offset + length).map_err(|e| e.to_string())?,
        );
        let data = bytes
            .get(start..end)
            .ok_or_else(|| format!("KTX2 level {level} runs past the end of the file"))?;
        let shift = u32::try_from(level).unwrap_or(u32::MAX);
        let (w, h) = ((width >> shift).max(1), (height >> shift).max(1));
        let expected = format.level_bytes(w, h);
        if data.len() != expected {
            return Err(format!(
                "KTX2 level {level} is {w}x{h} {} and should be {expected} bytes, not {}",
                format.name(),
                data.len()
            ));
        }
        levels.push(data.to_vec());
    }
    let image = CompressedImage {
        format,
        width,
        height,
        srgb,
        levels,
    };
    if !image.is_consistent() {
        return Err("KTX2 levels do not match its size".into());
    }
    Ok(image)
}

/// Writes `image` as a `.ktx2` file.
///
/// # Panics
/// `image` has no levels, or a level that is not the size its format calls
/// for ([`CompressedImage::is_consistent`]): the file would not read back.
#[must_use]
pub fn write(image: &CompressedImage) -> Vec<u8> {
    assert!(
        image.is_consistent(),
        "{} texture levels must match their format",
        image.format.name()
    );
    let levels = image.level_count().max(1);
    let index = HEADER + (levels as usize) * ENTRY;
    // Level data starts on a block boundary; 16 suits both formats.
    let first = index.next_multiple_of(16);
    let mut out = Vec::with_capacity(first + image.gpu_bytes());
    out.extend_from_slice(&IDENTIFIER);
    let words = [
        image.format.vk(image.srgb),
        1, // typeSize: one byte per texel unit, as every block format has
        image.width,
        image.height,
        0, // pixelDepth: not a 3D texture
        0, // layerCount: not an array
        1, // faceCount: not a cubemap
        levels,
        0, // supercompressionScheme: the blocks are the data
        0, // dfdByteOffset
        0, // dfdByteLength
        0, // kvdByteOffset
        0, // kvdByteLength
    ];
    for word in words {
        out.extend_from_slice(&word.to_le_bytes());
    }
    // No supercompression, so the global data comes to nothing.
    out.extend_from_slice(&0_u64.to_le_bytes());
    out.extend_from_slice(&0_u64.to_le_bytes());
    let mut at = first;
    for data in &image.levels {
        out.extend_from_slice(&(at as u64).to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        at += data.len();
    }
    out.resize(at, 0);
    let mut at = first;
    for data in &image.levels {
        out[at..at + data.len()].copy_from_slice(data);
        at += data.len();
    }
    out
}

/// The compressed variants of the image at `path` that exist on disk: what
/// `automata-cli texture` writes beside it.
///
/// The families are the ones a shipping build wants: `NAME.bc.ktx2` for
/// desktop GPUs (BC1 or BC3) and `NAME.etc2.ktx2` for WebGL2 and Android
/// (ETC2 RGB or ETC2 RGBA), in that order — the one the most devices sample
/// first. A variant's blocks are read the same whatever the device can
/// sample: one whose family is missing takes the other, or the decoded
/// pixels.
#[must_use]
pub fn variants(path: &Path) -> Vec<PathBuf> {
    FAMILIES
        .into_iter()
        .map(|family| variant_path(path, family))
        .filter(|candidate| candidate.is_file())
        .collect()
}

/// Where the compressed variant of `path` in `family` goes: `NAME.FAMILY.ktx2`
/// beside the image, which is the name [`variants`] looks for. The family is
/// part of the name so one project can ship a variant per kind of GPU and let
/// each device read the one it samples.
#[must_use]
pub fn variant_path(path: &Path, family: &str) -> PathBuf {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("texture");
    path.with_file_name(format!("{stem}.{family}.ktx2"))
}

/// Reads a `.ktx2` through a cache: the blocks are parsed once per file
/// stamp, so a hundred objects sharing one texture parse it once.
///
/// # Errors
/// See [`read`], or the file is missing.
pub fn load(path: &Path) -> Result<Arc<CompressedImage>, String> {
    static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
    let stamp = crate::modified(path).ok_or_else(|| "not found".to_string())?;
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let entries = cache.get_or_insert_with(HashMap::new);
    if let Some((at, result)) = entries.get(path) {
        if *at == stamp {
            return result.clone();
        }
    }
    let result = std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| read(&bytes))
        .map(Arc::new);
    entries.insert(path.to_path_buf(), (stamp, result.clone()));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(format: BlockFormat, width: u32, height: u32, srgb: bool) -> CompressedImage {
        let levels = (0..automata_renderer::mip_count(width, height))
            .map(|level| {
                let (w, h) = ((width >> level).max(1), (height >> level).max(1));
                // Each level a different byte, so a mix-up shows.
                vec![u8::try_from(level).unwrap_or(0); format.level_bytes(w, h)]
            })
            .collect();
        CompressedImage {
            format,
            width,
            height,
            srgb,
            levels,
        }
    }

    #[test]
    fn a_written_file_reads_back_identically() {
        for format in BlockFormat::ALL {
            for srgb in [false, true] {
                let written = image(format, 8, 8, srgb);
                let bytes = write(&written);
                assert_eq!(&bytes[..12], &IDENTIFIER);
                assert_eq!(read(&bytes).unwrap(), written);
            }
        }
    }

    #[test]
    fn the_header_says_what_the_texture_is() {
        let bytes = write(&image(BlockFormat::Bc3, 64, 32, true));
        assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 138);
        assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(bytes[20..24].try_into().unwrap()), 64);
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 32);
        assert_eq!(u32::from_le_bytes(bytes[32..36].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(bytes[36..40].try_into().unwrap()), 1);
        // 64x32 has 7 levels.
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 7);
        assert_eq!(u32::from_le_bytes(bytes[44..48].try_into().unwrap()), 0);
    }

    #[test]
    fn levels_start_on_a_block_boundary() {
        let bytes = write(&image(BlockFormat::Bc1, 16, 16, false));
        let count = u32::from_le_bytes(bytes[40..44].try_into().unwrap());
        for level in 0..count as usize {
            let at = HEADER + level * ENTRY;
            let offset = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
            assert_eq!(offset % 8, 0, "level {level} at {offset}");
            assert!(offset >= (HEADER + (count as usize) * ENTRY) as u64);
        }
    }

    #[test]
    fn something_that_is_not_a_ktx2_file_says_so() {
        assert!(read(b"nope").unwrap_err().contains("not a KTX2"));
        assert!(read(&[0; 96]).unwrap_err().contains("not a KTX2"));
    }

    #[test]
    fn a_supercompressed_file_is_refused_by_name() {
        let mut bytes = write(&image(BlockFormat::Bc1, 8, 8, false));
        bytes[44..48].copy_from_slice(&2_u32.to_le_bytes());
        let message = read(&bytes).unwrap_err();
        assert!(message.contains("Basis UASTC"), "{message}");
    }

    #[test]
    fn a_format_the_engine_cannot_sample_is_refused() {
        let mut bytes = write(&image(BlockFormat::Bc1, 8, 8, false));
        // BC7: 145.
        bytes[12..16].copy_from_slice(&145_u32.to_le_bytes());
        assert!(read(&bytes).unwrap_err().contains("145"));
    }

    #[test]
    fn a_level_that_disagrees_with_its_size_is_refused() {
        let written = image(BlockFormat::Bc1, 8, 8, false);
        let mut bytes = write(&written);
        // Claim the first level is a byte shorter than it is.
        let at = HEADER + 8;
        let length = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) - 1;
        bytes[at..at + 8].copy_from_slice(&length.to_le_bytes());
        assert!(read(&bytes).unwrap_err().contains("should be"));
    }

    #[test]
    fn the_variant_of_an_image_is_beside_it() {
        let folder = std::env::temp_dir().join("automata-ktx2-variants");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let source = folder.join("rock.png");
        std::fs::write(&source, b"not really a png").unwrap();
        let none: Vec<PathBuf> = Vec::new();
        assert_eq!(variants(&source), none, "no variant yet");
        let variant = folder.join("rock.bc.ktx2");
        std::fs::write(&variant, write(&image(BlockFormat::Bc1, 8, 8, true))).unwrap();
        assert_eq!(variants(&source), vec![variant.clone()]);
        // The other family, for the devices without BC: both are read, BC
        // first, so a desktop GPU takes the blocks it has and a browser the
        // others.
        let etc2 = folder.join("rock.etc2.ktx2");
        std::fs::write(&etc2, write(&image(BlockFormat::Etc2Rgba, 8, 8, true))).unwrap();
        assert_eq!(variants(&source), vec![variant.clone(), etc2.clone()]);
        assert_eq!(load(&etc2).unwrap().format, BlockFormat::Etc2Rgba);
        // It loads through the cache, and again without re-reading.
        let blocks = load(&variant).unwrap();
        assert_eq!((blocks.width, blocks.height), (8, 8));
        assert!(Arc::ptr_eq(&blocks, &load(&variant).unwrap()));
        // A variant that goes away is looked for again, not answered from
        // the cache.
        std::fs::remove_file(&variant).unwrap();
        assert!(load(&variant).is_err(), "a removed file is not served");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
