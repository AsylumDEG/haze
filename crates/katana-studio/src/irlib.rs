//! Cabinet IR library: plain .wav files in `<library>/irs`, flat, one file per IR.
//!
//! Filled by `haze import-ir` or by pasting a folder into the Practice page's path field, e.g. an
//! unzipped Tone3000 IR pack. The PC engine plays them in its user IR slot; the Katana itself
//! cannot load IRs, so this is PC mode only.

use std::path::{Path, PathBuf};

/// Longer than this is not a cabinet IR (a DI take, a song): skipped on import.
const MAX_IR_SECONDS: f32 = 2.0;

pub fn dir(root: &Path) -> PathBuf {
    root.join("irs")
}

fn is_wav(p: &Path) -> bool {
    p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav"))
}

/// IR files, sorted by name (case-insensitive).
pub fn list(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir(root))
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_wav(p)).collect())
        .unwrap_or_default();
    v.sort_by_key(|p| label(p).to_lowercase());
    v
}

pub fn label(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn walk(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let mut kids: Vec<PathBuf> = std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        kids.sort();
        kids.iter().for_each(|k| walk(k, out));
    } else if is_wav(p) {
        out.push(p.to_path_buf());
    }
}

/// Copy one .wav or every .wav under a folder into the library. Files from a folder are named
/// `<folder> - <file>`, since IR packs reuse names like `SM57 Cap.wav` across cabinets.
/// Returns the paths now in the library (already present identical files included), in order.
pub fn import(root: &Path, src: &Path) -> Result<Vec<PathBuf>, String> {
    if !src.exists() {
        return Err(format!("nie ma {}", src.display()));
    }
    if src.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip")) {
        return Err("rozpakuj najpierw archiwum .zip i podaj folder".into());
    }
    let mut files = vec![];
    walk(src, &mut files);
    if files.is_empty() {
        return Err("brak plików .wav".into());
    }
    let dst_dir = dir(root);
    std::fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
    let mut got = vec![];
    let mut skipped = vec![];
    for f in &files {
        match haze_dsp::conv::wav_seconds(f) {
            Ok(s) if s <= MAX_IR_SECONDS => {}
            Ok(s) => {
                skipped.push(format!("{} ({s:.1} s)", label(f)));
                continue;
            }
            Err(e) => {
                skipped.push(format!("{} ({e})", label(f)));
                continue;
            }
        }
        let name = match f.parent().filter(|_| src.is_dir()).and_then(|p| p.file_name()) {
            Some(folder) => format!("{} - {}", folder.to_string_lossy(), label(f)),
            None => label(f),
        };
        let bytes = std::fs::read(f).map_err(|e| e.to_string())?;
        let mut dst = dst_dir.join(format!("{name}.wav"));
        let mut n = 2;
        // same name: keep it if it is the same file, otherwise number the new one
        while dst.exists() && std::fs::read(&dst).ok().as_deref() != Some(&bytes[..]) {
            dst = dst_dir.join(format!("{name} ({n}).wav"));
            n += 1;
        }
        if !dst.exists() {
            std::fs::write(&dst, &bytes).map_err(|e| e.to_string())?;
        }
        got.push(dst);
    }
    if !skipped.is_empty() {
        eprintln!("pominięte (nie IR albo zły plik): {}", skipped.join(", "));
    }
    if got.is_empty() {
        return Err("żaden plik nie wygląda na IR (≤ 2 s)".into());
    }
    Ok(got)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(p: &Path, secs: f32) {
        let mut x = vec![0f32; (48000.0 * secs) as usize * 2];
        x[0] = 0.9;
        haze_dsp::write_wav(p, 48000, &x).unwrap();
    }

    #[test]
    fn import_folder_names_dedups_and_skips_long() {
        let t = std::env::temp_dir().join(format!("haze-irlib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let pack = t.join("src/Mesa 4x12");
        std::fs::create_dir_all(&pack).unwrap();
        wav(&pack.join("SM57.wav"), 0.2);
        wav(&pack.join("riff.wav"), 3.0);
        let root = t.join("lib");
        let got = import(&root, &t.join("src")).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(label(&got[0]), "Mesa 4x12 - SM57");
        // the same pack again: nothing new
        assert_eq!(import(&root, &t.join("src")).unwrap(), got);
        assert_eq!(list(&root).len(), 1);
        // a different file with the same name gets a number
        wav(&pack.join("SM57.wav"), 0.3);
        import(&root, &t.join("src")).unwrap();
        let names: Vec<String> = list(&root).iter().map(|p| label(p)).collect();
        assert_eq!(names, ["Mesa 4x12 - SM57", "Mesa 4x12 - SM57 (2)"]);
        let _ = std::fs::remove_dir_all(&t);
    }
}
