use super::config::options::memory_bytes;
use crate::storage::{lock, paths::under};
use anyhow::{Result, ensure};
use std::{
    fs::{self, File, TryLockError},
    io::{ErrorKind, Read, Write},
    path::Path,
};

const GIB: u64 = 1 << 30;

#[cfg(windows)]
fn physical_memory() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: status is writable and dwLength describes the entire native structure.
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0)
        .then_some((status.ullAvailPhys, status.ullTotalPhys))
}

#[cfg(not(windows))]
fn physical_memory() -> Option<(u64, u64)> {
    None
}

fn gib(bytes: u64) -> String {
    format!("{:.2} GiB", bytes as f64 / GIB as f64)
}

pub(super) fn admit(root: &Path, view: &Path, args: &[String], allow: bool) -> Result<File> {
    let size = args.iter().rev().find_map(|arg| {
        ["-Xmx", "-XX:MaxHeapSize=", "-mx"]
            .iter()
            .find_map(|prefix| arg.strip_prefix(prefix))
    });
    let heap = size.and_then(|s| memory_bytes("max_memory", s).ok());
    let ram = physical_memory();
    eprintln!(
        "Maximum JVM heap: {}; available physical memory: {}.",
        size.unwrap_or("unknown"),
        ram.map(|(available, _)| gib(available))
            .as_deref()
            .unwrap_or("unknown")
    );
    reserve(root, view, heap, ram, allow)
}

fn reserve(
    root: &Path,
    view: &Path,
    heap: Option<u64>,
    ram: Option<(u64, u64)>,
    allow: bool,
) -> Result<File> {
    // Serialize admission only. A shared file lock advertises this heap until Java exits.
    let _guard = lock(&under(root, "instances.lock")?, true)?;
    let mut active = 0;
    let mut other_heaps = 0u64;
    let work = under(root, "work")?;
    for entry in fs::read_dir(&work)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|s| s.starts_with("run-")) else {
            continue;
        };
        if !entry.file_type()?.is_dir() || entry.path() == view {
            continue;
        }
        let path = under(&work, &format!("{name}/heap.bytes"))?;
        let mut file = match File::options().read(true).write(true).open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        match file.try_lock() {
            Ok(()) => continue, // Left over after a terminated launcher.
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        let mut bytes = [0; 8];
        file.read_exact(&mut bytes)?;
        other_heaps = other_heaps.saturating_add(u64::from_le_bytes(bytes));
        active += 1;
    }
    if let (Some(heap), Some((available, total))) = (heap, ram) {
        let required = heap.saturating_add(GIB);
        if required > available || required.saturating_add(other_heaps) > total {
            eprintln!(
                "Memory warning: {active} other active launch(es) in this workspace, {} in other JVM heap limits. Allow 1 GiB above the heap limits for Windows and native memory.",
                gib(other_heaps)
            );
            ensure!(
                active == 0 || allow,
                "Concurrent launch stopped. Close another instance or use --allow-low-memory to continue."
            );
        }
    }
    let mut reservation = File::create_new(under(view, "heap.bytes")?)?;
    reservation.write_all(&heap.unwrap_or(0).to_le_bytes())?;
    reservation.lock_shared()?;
    Ok(reservation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_admission_uses_live_heap_limits_and_available_ram() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let work = root.join("work");
        let first = work.join("run-first");
        let second = work.join("run-second");
        fs::create_dir_all(&first)?;
        fs::create_dir(&second)?;
        let live = reserve(
            root,
            &first,
            Some(8 * GIB),
            Some((5 * GIB, 16 * GIB)),
            false,
        )?;
        for ram in [(14 * GIB, 16 * GIB), (6 * GIB, 32 * GIB)] {
            assert!(
                reserve(root, &second, Some(8 * GIB), Some(ram), false)
                    .unwrap_err()
                    .to_string()
                    .contains("--allow-low-memory")
            );
        }
        let allowed = reserve(
            root,
            &second,
            Some(8 * GIB),
            Some((6 * GIB, 16 * GIB)),
            true,
        )?;
        drop(allowed);
        fs::remove_file(second.join("heap.bytes"))?;
        drop(live);
        reserve(
            root,
            &second,
            Some(8 * GIB),
            Some((6 * GIB, 16 * GIB)),
            false,
        )?;
        Ok(())
    }
}
