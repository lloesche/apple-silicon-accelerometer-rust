//! Named shared memory, as Python's `SharedMemory` makes it: the name after
//! a slash, for its owner only.

use std::ffi::CString;
use std::io;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicU32, Ordering};

/// A piece of shared memory. It stays usable when its name is taken away;
/// dropping it leaves the name.
#[derive(Debug)]
pub struct Segment {
    name: CString,
    base: NonNull<u8>,
    len: usize,
}

impl Segment {
    /// Makes a new segment, all zeros, of at least `bytes` bytes (macOS
    /// rounds up to whole pages). Fails if the name is taken.
    pub fn create(name: &str, bytes: usize) -> io::Result<Self> {
        let name = c_name(name)?;
        let fd = open(&name, libc::O_CREAT | libc::O_EXCL | libc::O_RDWR)?;
        let made = libc::off_t::try_from(bytes)
            .map_err(io::Error::other)
            // SAFETY: `fd` is open.
            .and_then(|size| check(unsafe { libc::ftruncate(fd.0, size) }))
            .and_then(|_| map(&fd));
        match made {
            Ok((base, len)) => Ok(Self { name, base, len }),
            Err(error) => {
                // SAFETY: `name` ends in a zero byte.
                unsafe { libc::shm_unlink(name.as_ptr()) };
                Err(error)
            }
        }
    }

    /// Opens the segment that has this name.
    pub fn attach(name: &str) -> io::Result<Self> {
        let name = c_name(name)?;
        let (base, len) = map(&open(&name, libc::O_RDWR)?)?;
        Ok(Self { name, base, len })
    }

    /// Whether any segment has this name, another user's included.
    pub fn exists(name: &str) -> io::Result<bool> {
        match open(&c_name(name)?, libc::O_RDONLY) {
            Ok(_) => Ok(true),
            Err(error) => match error.kind() {
                io::ErrorKind::NotFound => Ok(false),
                io::ErrorKind::PermissionDenied => Ok(true),
                _ => Err(error),
            },
        }
    }

    /// Takes a name away; fine if nothing has it.
    pub fn unlink(name: &str) -> io::Result<()> {
        let name = c_name(name)?;
        // SAFETY: `name` ends in a zero byte.
        match check(unsafe { libc::shm_unlink(name.as_ptr()) }) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Whether the segment's name still leads to it, and not to one that
    /// another program made since. macOS has nothing to tell two segments
    /// apart by, so the unused word at `spare` is changed for a moment and
    /// looked for through the name.
    pub fn has_its_name(&self, spare: usize) -> bool {
        let Ok(fd) = open(&self.name, libc::O_RDWR) else {
            return false;
        };
        let Ok((base, len)) = map(&fd) else {
            return false;
        };
        let named = Self {
            name: self.name.clone(),
            base,
            len,
        };
        if named.len != self.len {
            return false;
        }
        let (ours, theirs) = (self.word(spare), named.word(spare));
        let before = ours.load(Ordering::SeqCst);
        // Twice, so that a word which happens to hold the first mark in
        // the other segment does not pass for ours.
        let same = [!before, before ^ 0x5A5A_5A5A].into_iter().all(|mark| {
            ours.store(mark, Ordering::SeqCst);
            theirs.load(Ordering::SeqCst) == mark
        });
        ours.store(before, Ordering::SeqCst);
        same
    }

    /// Its size in bytes, whole pages.
    #[expect(clippy::len_without_is_empty, reason = "it never is")]
    pub fn len(&self) -> usize {
        self.len
    }

    /// The aligned 32-bit word at `at`.
    pub fn word(&self, at: usize) -> &AtomicU32 {
        assert!(
            at.is_multiple_of(4) && at + 4 <= self.len,
            "no word at {at}"
        );
        // SAFETY: in bounds and aligned (a mapping starts on a page), and
        // mapped for as long as `self` lives.
        unsafe { AtomicU32::from_ptr(self.base.as_ptr().add(at).cast()) }
    }

    /// Copies `bytes` in at `at`.
    pub fn write(&self, at: usize, bytes: &[u8]) {
        assert!(at + bytes.len() <= self.len, "past the end at {at}");
        // SAFETY: in bounds; nothing in this process holds a reference to
        // the bytes, which other programs may be reading.
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), self.base.as_ptr().add(at), bytes.len()) }
    }

    /// Copies the `N` bytes at `at` out.
    pub fn read<const N: usize>(&self, at: usize) -> [u8; N] {
        assert!(at + N <= self.len, "past the end at {at}");
        // SAFETY: in bounds, and any bytes are a valid `[u8; N]`.
        unsafe { self.base.as_ptr().add(at).cast::<[u8; N]>().read() }
    }
}

impl Drop for Segment {
    fn drop(&mut self) {
        // SAFETY: mapped by `map`, and no longer used.
        unsafe { libc::munmap(self.base.as_ptr().cast(), self.len) };
    }
}

/// A file descriptor that closes itself; the memory stays mapped.
struct Fd(libc::c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        // SAFETY: open, and closed only here.
        unsafe { libc::close(self.0) };
    }
}

fn c_name(name: &str) -> io::Result<CString> {
    Ok(CString::new(format!("/{name}"))?)
}

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

fn open(name: &CString, flags: libc::c_int) -> io::Result<Fd> {
    // SAFETY: `name` ends in a zero byte; the mode is read with O_CREAT.
    check(unsafe { libc::shm_open(name.as_ptr(), flags, 0o600 as libc::c_uint) }).map(Fd)
}

/// Maps a whole segment for reading and writing.
fn map(fd: &Fd) -> io::Result<(NonNull<u8>, usize)> {
    // SAFETY: zeros are a valid `stat`, which `fstat` fills.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: `fd` is open and `stat` is ours.
    check(unsafe { libc::fstat(fd.0, &mut stat) })?;
    let len = usize::try_from(stat.st_size).map_err(io::Error::other)?;
    // SAFETY: a new mapping, at an address the system picks.
    let base = unsafe {
        libc::mmap(
            ptr::null_mut(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd.0,
            0,
        )
    };
    if base == libc::MAP_FAILED {
        return Err(io::Error::last_os_error());
    }
    let base = NonNull::new(base.cast()).ok_or_else(|| io::Error::other("mapped at zero"))?;
    Ok((base, len))
}
