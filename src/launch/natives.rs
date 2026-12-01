use crate::storage::{archive, paths::under};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

pub(super) fn extract(jar: fs::File, natives: &Path, exclude: &[String]) -> Result<()> {
    let mut zip = zip::ZipArchive::new(jar)?;
    for (name, index) in archive::index(&mut zip)?.0 {
        if name.starts_with("META-INF/") || exclude.iter().any(|prefix| name.starts_with(prefix)) {
            continue;
        }
        let target = under(natives, &name)?;
        fs::create_dir_all(
            target
                .parent()
                .context("missing native library directory")?,
        )?;
        let mut output = fs::File::create_new(&target)
            .with_context(|| format!("extract native library {name}"))?;
        let member = zip.by_index(index)?;
        let expected = member.size();
        ensure!(
            io::copy(&mut member.take(expected + 1), &mut output)? == expected,
            "native library size mismatch: {name}"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn extracts_only_selected_members_and_refuses_path_escape() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let jar = dir.path().join("natives.jar");
        let native_dir = dir.path().join("natives");
        fs::create_dir(&native_dir)?;
        let make_jar = |names: &[&str]| -> Result<fs::File> {
            let mut zip = zip::ZipWriter::new(fs::File::create(&jar)?);
            for name in names {
                zip.start_file(*name, zip::write::SimpleFileOptions::default())?;
                zip.write_all(b"fixture")?;
            }
            zip.finish()?;
            Ok(fs::File::open(&jar)?)
        };
        extract(
            make_jar(&["META-INF/MANIFEST.MF", "excluded/skip", "bin/input.dll"])?,
            &native_dir,
            &["excluded/".into()],
        )?;
        assert_eq!(fs::read(native_dir.join("bin/input.dll"))?, b"fixture");
        assert!(!native_dir.join("META-INF").exists());
        assert!(!native_dir.join("excluded").exists());
        assert!(extract(make_jar(&["valid.dll", "../escape.dll"])?, &native_dir, &[]).is_err());
        assert!(!native_dir.join("valid.dll").exists());
        assert!(!dir.path().join("escape.dll").exists());
        Ok(())
    }
}
