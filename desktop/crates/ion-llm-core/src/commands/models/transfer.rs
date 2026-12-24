//! What a download does with the network and the disk: streaming that can be
//! cancelled, the check for free space and the folder it writes into.

use futures_util::StreamExt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

use crate::{IonError, IonResult};

/// Free space a download must leave on the disk.
pub(super) const DISK_HEADROOM: u64 = 1_000_000_000;

/// Reading the mounts can hang on a stuck network or FUSE mount; the space
/// check is skipped then.
pub(super) const DISK_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// `Cancelled` once `cancel_download` has been called.
pub(super) fn check_cancel(cancel: &AtomicBool) -> IonResult<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(IonError::Cancelled);
    }
    Ok(())
}

/// How often a download waiting on the network checks its own cancel flag.
pub(super) const CANCEL_POLL: Duration = Duration::from_millis(500);

/// The next chunk of `stream`, or None at its end or once cancelled; a stalled
/// stream still sees the cancel within `CANCEL_POLL`.
pub(super) async fn next_chunk<S: futures_util::Stream + Unpin>(
    stream: &mut S,
    cancel: &AtomicBool,
) -> Option<S::Item> {
    loop {
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        if let Ok(next) = tokio::time::timeout(CANCEL_POLL, stream.next()).await {
            return next;
        }
    }
}

/// Cancel only network futures. Disk writes still finish/flush before the
/// activity guard is released, so path changes cannot race pending writes.
pub(super) async fn cancellable_network<T>(
    cancel: &AtomicBool,
    work: impl std::future::Future<Output = IonResult<T>>,
) -> IonResult<T> {
    check_cancel(cancel)?;
    tokio::select! {
        result = work => result,
        _ = async {
            while !cancel.load(Ordering::Acquire) {
                tokio::time::sleep(CANCEL_POLL).await;
            }
        } => Err(IonError::Cancelled),
    }
}

pub(super) async fn write_download_stream<S, C, E>(
    stream: &mut S,
    out: &mut tokio::fs::File,
    path: &Path,
    cancel: &AtomicBool,
    mut remaining: Option<u64>,
    mut advanced: impl FnMut(&[u8]),
) -> IonResult<()>
where
    S: futures_util::Stream<Item = Result<C, E>> + Unpin,
    C: AsRef<[u8]>,
{
    let mut stream_result = Ok(());
    while let Some(chunk) = next_chunk(stream, cancel).await {
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(_) => {
                stream_result = Err(IonError::upstream(format!(
                    "The Hugging Face download to {} was interrupted. Check your connection and retry.", path.display()
                ), true));
                break;
            }
        };
        if let Some(budget) = remaining {
            let Some(left) = budget.checked_sub(chunk.as_ref().len() as u64) else {
                stream_result = Err(IonError::upstream(
                    "The response exceeds its admitted download size. Retry the download to refresh repository metadata.".into(),
                    true,
                ));
                break;
            };
            remaining = Some(left);
        }
        if let Err(e) = out.write_all(chunk.as_ref()).await {
            stream_result = Err(IonError::io(path, e));
            break;
        }
        advanced(chunk.as_ref());
    }
    // Finish queued filesystem work even on a network/write error before
    // releasing the download admission and exposing these bytes to a resume.
    out.flush().await.map_err(|e| IonError::io(path, e))?;
    out.sync_all().await.map_err(|e| IonError::io(path, e))?;
    stream_result?;
    check_cancel(cancel)
}

pub(super) fn create_download_target(target: &Path) -> IonResult<()> {
    // The selected root must still exist after metadata requests. Creating
    // only this direct child never recreates a missing configured models root.
    match fs::create_dir(target) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && target.is_dir() => Ok(()),
        Err(error) => Err(IonError::io(target, error)),
    }
}

/// Refuse a download that would not fit, with DISK_HEADROOM to spare, on the
/// filesystem holding `dir`. Query the destination itself, including mounted
/// network folders; an unknown capacity or timed-out probe cannot admit a write.
pub(super) async fn ensure_disk_space(
    dir: &Path,
    needed: u64,
    available: fn(&Path) -> IonResult<u64>,
) -> IonResult<()> {
    // Even zero payload bytes can create folders or update a manifest.
    // Always verify the destination and leave the shared metadata headroom.
    checked_disk_space(dir.to_path_buf(), needed, DISK_PROBE_TIMEOUT, available).await
}

pub(super) async fn checked_disk_space(
    dir: PathBuf,
    needed: u64,
    timeout: Duration,
    probe: impl FnOnce(&Path) -> IonResult<u64> + Send + 'static,
) -> IonResult<()> {
    let checked_dir = dir.clone();
    let probe = tokio::task::spawn_blocking(move || {
        let available = probe(&checked_dir)?;
        check_room(needed, available, &checked_dir)
    });
    tokio::time::timeout(timeout, probe)
        .await
        .map_err(|_| {
            IonError::internal(format!(
                "The disk-space check for {} timed out. Check the folder and retry the download.",
                dir.display()
            ))
        })?
        .map_err(|_| {
            IonError::internal(format!(
                "The disk-space check for {} stopped. Restart ion and retry the download.",
                dir.display()
            ))
        })?
}

pub(super) fn available_space(dir: &Path) -> IonResult<u64> {
    #[cfg(windows)]
    {
        windows_available_space(dir)
    }
    #[cfg(unix)]
    {
        unix_available_space(dir)
    }
    #[cfg(not(any(windows, unix)))]
    {
        Err(IonError::internal(format!("Cannot verify free space for {} on this platform. Use a supported platform to download the model.", dir.display())))
    }
}

#[cfg(windows)]
pub(super) fn windows_available_space(dir: &Path) -> IonResult<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    // Canonicalization follows folder junctions and preserves the extended
    // Windows prefix. Both filesystem calls run only in a blocking worker.
    let canonical = fs::canonicalize(dir).map_err(|e| IonError::io(dir, e))?;
    let mut wide: Vec<u16> = canonical.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(IonError::validation(format!(
            "The models folder {} contains a NUL character. Select a valid folder in Settings.",
            dir.display()
        )));
    }
    if wide.last() != Some(&92) {
        wide.push(92);
    }
    wide.push(0);
    let mut available = 0u64;
    // SAFETY: wide is a terminated UTF-16 directory; output is a valid u64.
    if unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(IonError::io(dir, io::Error::last_os_error()));
    }
    Ok(available)
}

#[cfg(unix)]
// statvfs field widths differ across Unix targets (macOS f_bavail is 32-bit), so
// a cast one target needs is a same-type cast on another.
#[allow(clippy::unnecessary_cast)]
pub(super) fn unix_available_space(dir: &Path) -> IonResult<u64> {
    use std::os::fd::AsRawFd;

    // Keep the actual directory open through the query. This handles tmpfs,
    // NFS/CIFS and paths reached through links without a guessed parent mount.
    let directory = fs::File::open(dir).map_err(|e| IonError::io(dir, e))?;
    if !directory
        .metadata()
        .map_err(|e| IonError::io(dir, e))?
        .is_dir()
    {
        return Err(IonError::internal(format!(
            "The models folder {} is not a directory. Choose a folder in Settings.",
            dir.display()
        )));
    }
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: directory owns a live descriptor; stats points to a zeroed,
    // correctly sized statvfs that is read only after the successful call.
    if unsafe { libc::fstatvfs(directory.as_raw_fd(), stats.as_mut_ptr()) } != 0 {
        return Err(IonError::io(dir, io::Error::last_os_error()));
    }
    let stats = unsafe { stats.assume_init() };
    available_block_bytes(stats.f_bavail as u64, stats.f_frsize as u64).ok_or_else(|| {
        IonError::internal(format!("The filesystem reported an invalid available-space value for {}. Check the folder and retry before downloading.", dir.display()))
    })
}

#[cfg(any(unix, test))]
pub(super) fn available_block_bytes(blocks: u64, fragment_size: u64) -> Option<u64> {
    // f_bavail excludes blocks reserved from ordinary users. Do not substitute
    // f_bfree, a filesystem total or saturating arithmetic for unavailable data.
    blocks
        .checked_mul(fragment_size)
        .filter(|_| fragment_size != 0)
}

pub(super) fn check_room(needed: u64, available: u64, mount: &Path) -> IonResult<()> {
    if needed
        .checked_add(DISK_HEADROOM)
        .is_some_and(|total| total <= available)
    {
        return Ok(());
    }
    Err(IonError::internal(format!(
        "Not enough disk space: the download needs {} more (plus {} to spare), but {} has only {} free. Free space or choose another models folder in Settings.",
        format_gb(needed),
        format_gb(DISK_HEADROOM),
        mount.display(),
        format_gb(available)
    )))
}

/// Bytes in decimal GB, the unit Hugging Face lists sizes in.
pub(super) fn format_gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}
