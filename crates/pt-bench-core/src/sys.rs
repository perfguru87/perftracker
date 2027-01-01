//! What every operating system does in its own way: memory from the system, aligned buffers, I/O past the cache
use std::alloc::Layout;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::ptr::NonNull;

/// The size of a page of the memory
pub fn page_size() -> usize {
    #[cfg(unix)]
    {
        // SAFETY: sysconf only reads a constant of the system
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        usize::try_from(size).ok().filter(|s| *s > 0).unwrap_or(4096)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
        // SAFETY: GetSystemInfo fills the structure, and all zeros are a valid value of it
        let info = unsafe {
            let mut info: SYSTEM_INFO = std::mem::zeroed();
            GetSystemInfo(&raw mut info);
            info
        };
        (info.dwPageSize as usize).max(4096)
    }
    #[cfg(not(any(unix, windows)))]
    {
        4096
    }
}

/// Anonymous memory directly from the system, not from an allocator
pub struct Mapping {
    ptr: NonNull<u8>,
    len: usize,
}

impl Mapping {
    pub fn new(len: usize) -> io::Result<Self> {
        #[cfg(unix)]
        {
            // SAFETY: a new private anonymous mapping, the system selects the address
            let ptr = unsafe {
                libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANON, -1, 0)
            };
            if ptr == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            NonNull::new(ptr.cast()).map(|ptr| Self { ptr, len }).ok_or_else(|| io::Error::other("mmap returned null"))
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
            // SAFETY: new committed pages, the system selects the address
            let ptr = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
            NonNull::new(ptr.cast()).map(|ptr| Self { ptr, len }).ok_or_else(io::Error::last_os_error)
        }
        #[cfg(not(any(unix, windows)))]
        {
            _ = len;
            Err(io::Error::new(io::ErrorKind::Unsupported, "no anonymous memory on this system"))
        }
    }

    /// Writes one byte at `offset`: the first write to a page makes the system give a real page
    #[inline]
    pub fn touch(&mut self, offset: usize, value: u8) {
        assert!(offset < self.len);
        // SAFETY: the offset is inside of the mapping, which is writable and belongs only to this value
        unsafe { self.ptr.as_ptr().add(offset).write_volatile(value) };
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        #[cfg(unix)]
        // SAFETY: exactly the mapping of `new`
        unsafe {
            libc::munmap(self.ptr.as_ptr().cast(), self.len);
        }
        #[cfg(windows)]
        // SAFETY: exactly the pages of `new`
        unsafe {
            windows_sys::Win32::System::Memory::VirtualFree(self.ptr.as_ptr().cast(), 0, windows_sys::Win32::System::Memory::MEM_RELEASE);
        }
    }
}

// SAFETY: the mapping is plain memory with one owner
unsafe impl Send for Mapping {}

/// A call into the kernel that does almost nothing
#[inline]
pub fn cheap_syscall() -> u64 {
    #[cfg(unix)]
    {
        // SAFETY: getppid has no arguments and cannot fail. The C library does not cache it, unlike getpid
        u64::from(unsafe { libc::getppid() }.unsigned_abs())
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess};
        let mut code = 0_u32;
        // SAFETY: the pseudo handle of this process is always valid, and `code` lives during the call
        unsafe { GetExitCodeProcess(GetCurrentProcess(), &raw mut code) };
        u64::from(code)
    }
    #[cfg(not(any(unix, windows)))]
    {
        0
    }
}

/// The alignment that I/O past the cache needs on all systems
pub const IO_ALIGN: usize = 4096;

/// A buffer that begins at a multiple of `IO_ALIGN`
pub struct AlignedBuf {
    ptr: NonNull<u8>,
    layout: Layout,
}

impl AlignedBuf {
    pub fn new(len: usize) -> Self {
        let layout = Layout::from_size_align(len.max(IO_ALIGN), IO_ALIGN).expect("a valid layout of a buffer");
        // SAFETY: the layout has a size above zero
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
        let Some(ptr) = NonNull::new(ptr) else { std::alloc::handle_alloc_error(layout) };
        Self { ptr, layout }
    }
}

impl std::ops::Deref for AlignedBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: `layout.size()` initialized bytes, owned by this value
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.layout.size()) }
    }
}

impl std::ops::DerefMut for AlignedBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `deref`, and `&mut self` is the only access
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.layout.size()) }
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        // SAFETY: allocated in `new` with this layout
        unsafe { std::alloc::dealloc(self.ptr.as_ptr(), self.layout) };
    }
}

// SAFETY: plain memory with one owner
unsafe impl Send for AlignedBuf {}

/// Opens a file of the storage tests for reading and writing. The flag tells whether its I/O goes past the cache of the
/// system: without it a test measures the memory, not the storage
pub fn open_direct(path: &Path) -> io::Result<(File, bool)> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Some file systems, like tmpfs, do not know the flag
        if let Ok(file) = options.clone().custom_flags(libc::O_DIRECT).open(path) {
            return Ok((file, true));
        }
        options.open(path).map(|file| (file, false))
    }
    #[cfg(target_vendor = "apple")]
    {
        use std::os::fd::AsRawFd;
        let file = options.open(path)?;
        // SAFETY: fcntl on a descriptor that this function owns
        let direct = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) } == 0;
        Ok((file, direct))
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
        if let Ok(file) = options.clone().custom_flags(FILE_FLAG_NO_BUFFERING).open(path) {
            return Ok((file, true));
        }
        options.open(path).map(|file| (file, false))
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple", windows)))]
    {
        options.open(path).map(|file| (file, false))
    }
}

/// Reads the whole buffer at the offset
pub fn read_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
    }
    #[cfg(windows)]
    {
        let (mut done, len) = (0, buf.len());
        while done < len {
            match std::os::windows::fs::FileExt::seek_read(file, &mut buf[done..], offset + done as u64)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => done += n,
            }
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        _ = (file, buf, offset);
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Writes the whole buffer at the offset
pub fn write_at(file: &File, buf: &[u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::FileExt::write_all_at(file, buf, offset)
    }
    #[cfg(windows)]
    {
        let (mut done, len) = (0, buf.len());
        while done < len {
            match std::os::windows::fs::FileExt::seek_write(file, &buf[done..], offset + done as u64)? {
                0 => return Err(io::ErrorKind::WriteZero.into()),
                n => done += n,
            }
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        _ = (file, buf, offset);
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mapping_is_writable_memory() {
        let page = page_size();
        assert!(page.is_power_of_two());
        let mut mapping = Mapping::new(page * 4).unwrap();
        mapping.touch(0, 1);
        mapping.touch(page * 4 - 1, 2);
        assert!(cheap_syscall() > 0);
    }

    #[test]
    fn a_buffer_is_aligned_and_a_file_is_read_as_written() {
        let mut buf = AlignedBuf::new(IO_ALIGN * 2);
        assert_eq!(buf.as_ptr() as usize % IO_ALIGN, 0);
        buf.fill(7);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, vec![0_u8; IO_ALIGN * 4]).unwrap();
        let (file, _) = open_direct(&path).unwrap();
        write_at(&file, &buf, IO_ALIGN as u64).unwrap();
        let mut back = AlignedBuf::new(IO_ALIGN * 2);
        read_at(&file, &mut back, IO_ALIGN as u64).unwrap();
        assert_eq!(&*back, &*buf);
        read_at(&file, &mut back[..IO_ALIGN], 0).unwrap();
        assert!(back[..IO_ALIGN].iter().all(|b| *b == 0));
    }
}
