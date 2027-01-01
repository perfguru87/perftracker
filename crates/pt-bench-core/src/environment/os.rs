//! The tests of the operating system: memory from the kernel and from the allocator, switches between threads, page faults,
//! calls into the kernel, and small files
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::io::{PipeReader, PipeWriter, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;

use crate::data::Rng;
use crate::environment::cpu::each;
use crate::error::BenchError;
use crate::sys::{self, Mapping};
use crate::workload::{Context, KIB, MIB, Pulse, Seats, Task, TestDef, Workload};

pub fn tests() -> Vec<Box<dyn Workload>> {
    vec![
        Box::new(Map),
        Box::new(Alloc),
        Box::new(Switch { tcp: true }),
        Box::new(Switch { tcp: false }),
        Box::new(PageFault),
        Box::new(Syscall),
        Box::new(Files),
    ]
}

/// Gets memory from the kernel, uses its first page, and gives it back
struct Map;

impl Workload for Map {
    fn def(&self) -> TestDef {
        TestDef { id: "map", title: "map and unmap of anonymous memory", unit: "K ops/s", per: 1e3, weight: 0.5, nominal: 200.0 }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        let page = sys::page_size();
        Ok(each(workers, move |thread, pulse| {
            let mut rng = Rng::new(0x6D_6170 ^ thread as u64);
            while pulse.running() {
                for _ in 0..16 {
                    // From one page to 1 MiB
                    let len = (rng.below(MIB / page as u64) as usize + 1) * page;
                    let mut mapping = Mapping::new(len).map_err(|e| BenchError::failed("cannot map memory", e))?;
                    mapping.touch(0, 1);
                }
                pulse.add(16);
            }
            Ok(())
        }))
    }
}

/// The allocator of the system with blocks of many sizes that live for different times
struct Alloc;

struct Block {
    ptr: *mut u8,
    layout: Layout,
}

impl Workload for Alloc {
    fn def(&self) -> TestDef {
        TestDef { id: "alloc", title: "allocations of 16 B to 256 KiB", unit: "K ops/s", per: 1e3, weight: 1.0, nominal: 2000.0 }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        const LIVE: usize = 256;
        Ok(each(workers, |thread, pulse| {
            let mut rng = Rng::new(0x61_6C6C_6F63 ^ thread as u64);
            let mut live: Vec<Option<Block>> = (0..LIVE).map(|_| None).collect();
            let free = |block: Block| {
                // SAFETY: the block comes from `System.alloc` with this layout, and is freed once
                unsafe { System.dealloc(block.ptr, block.layout) }
            };
            let mut failed = false;
            while pulse.running() && !failed {
                let mut done = 0;
                for _ in 0..64 {
                    let slot = rng.below(LIVE as u64) as usize;
                    if let Some(block) = live[slot].take() {
                        free(block);
                        continue;
                    }
                    // Every power of two from 16 B to 128 KiB is equally likely, and a size is up to twice of it
                    let class = 16_u64 << rng.below(14);
                    let size = (class + rng.below(class)).min(256 * KIB) as usize;
                    let layout = Layout::from_size_align(size, 16).map_err(|e| BenchError::failed("a layout", e))?;
                    // SAFETY: the layout has a size above zero. The global allocator of the program can be another one, and
                    // the test is about the one of the system
                    let ptr = unsafe { System.alloc(layout) };
                    if ptr.is_null() {
                        failed = true;
                        break;
                    }
                    // SAFETY: both bytes are inside of the new block
                    unsafe {
                        ptr.write(slot as u8);
                        ptr.add(layout.size() - 1).write(1);
                    }
                    live[slot] = Some(Block { ptr, layout });
                    done += 1;
                }
                pulse.add(done);
            }
            live.into_iter().flatten().for_each(free);
            if failed { Err(BenchError::Failed("the system has no memory for a block".into())) } else { Ok(()) }
        }))
    }
}

const PING: u8 = 1;
const STOP: u8 = 2;
/// The size of a message of the TCP test
const MESSAGE: usize = 64;

enum Channel {
    Pipe(PipeReader, PipeWriter),
    Tcp(TcpStream),
}

impl Channel {
    fn send(&mut self, message: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Pipe(_, writer) => writer.write_all(message),
            Self::Tcp(stream) => stream.write_all(message),
        }
    }

    fn receive(&mut self, message: &mut [u8]) -> std::io::Result<()> {
        match self {
            Self::Pipe(reader, _) => reader.read_exact(message),
            Self::Tcp(stream) => stream.read_exact(message),
        }
    }
}

/// A worker is two threads that send a message to each other in turn. Every message makes the kernel switch from one thread
/// to the other one
struct Switch {
    tcp: bool,
}

struct SwitchTask {
    seats: Seats<Channel>,
    size: usize,
}

impl Task for SwitchTask {
    fn threads(&self) -> usize {
        self.seats.len()
    }

    fn run(&self, thread: usize, pulse: &Pulse<'_>) -> Result<(), BenchError> {
        let mut channel = self.seats.take(thread)?;
        let mut message = vec![PING; self.size];
        // The even thread of a pair leads. It ends the game with a last message, so nothing stays in the channel
        let result = (|| {
            if thread.is_multiple_of(2) {
                loop {
                    message[0] = if pulse.running() { PING } else { STOP };
                    channel.send(&message)?;
                    if message[0] == STOP {
                        return Ok(());
                    }
                    channel.receive(&mut message)?;
                    pulse.add(1);
                }
            }
            loop {
                channel.receive(&mut message)?;
                if message[0] == STOP {
                    return Ok(());
                }
                channel.send(&message)?;
            }
        })();
        result.map_err(|e: std::io::Error| {
            // A dropped channel wakes the other thread of the pair
            channel.spend();
            BenchError::failed("a thread cannot talk to its partner", e)
        })
    }
}

impl Workload for Switch {
    fn def(&self) -> TestDef {
        if self.tcp {
            TestDef {
                id: "tcp-switch",
                title: "ping-pong of two threads over TCP",
                unit: "K trips/s",
                per: 1e3,
                weight: 1.0,
                nominal: 30.0,
            }
        } else {
            TestDef {
                id: "pipe-switch",
                title: "ping-pong of two threads over pipes",
                unit: "K trips/s",
                per: 1e3,
                weight: 0.5,
                nominal: 50.0,
            }
        }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        let failed = |e| BenchError::failed("cannot connect two threads", e);
        let mut channels = vec![];
        for _ in 0..workers {
            if self.tcp {
                // Any free port of this computer
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(failed)?;
                let leader = TcpStream::connect(listener.local_addr().map_err(failed)?).map_err(failed)?;
                let (follower, _) = listener.accept().map_err(failed)?;
                for stream in [&leader, &follower] {
                    stream.set_nodelay(true).map_err(failed)?;
                }
                channels.extend([Channel::Tcp(leader), Channel::Tcp(follower)]);
            } else {
                let (there, back) = (std::io::pipe().map_err(failed)?, std::io::pipe().map_err(failed)?);
                channels.extend([Channel::Pipe(back.0, there.1), Channel::Pipe(there.0, back.1)]);
            }
        }
        Ok(Box::new(SwitchTask { seats: Seats::new(channels), size: if self.tcp { MESSAGE } else { 1 } }))
    }
}

/// Writes to every page of new memory: the kernel has to find and clear a page for each
struct PageFault;

impl Workload for PageFault {
    fn def(&self) -> TestDef {
        TestDef { id: "page-fault", title: "first write to pages of new memory", unit: "K faults/s", per: 1e3, weight: 1.0, nominal: 500.0 }
    }

    fn prepare(&self, cx: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        const REGION: usize = 32 * MIB as usize;
        cx.need_memory(REGION as u64 * u64::from(workers))?;
        let page = sys::page_size();
        Ok(each(workers, move |_, pulse| {
            while pulse.running() {
                let mut mapping = Mapping::new(REGION).map_err(|e| BenchError::failed("cannot map memory", e))?;
                for (n, offset) in (0..REGION).step_by(page).enumerate() {
                    mapping.touch(offset, n as u8);
                    if n % 64 == 63 {
                        pulse.add(64);
                        if !pulse.running() {
                            break;
                        }
                    }
                }
            }
            Ok(())
        }))
    }
}

/// The way into the kernel and back, with a call that does nothing else
struct Syscall;

impl Workload for Syscall {
    fn def(&self) -> TestDef {
        TestDef { id: "syscall", title: "calls into the kernel", unit: "M calls/s", per: 1e6, weight: 0.5, nominal: 5.0 }
    }

    fn prepare(&self, _: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        Ok(each(workers, |_, pulse| {
            while pulse.running() {
                for _ in 0..256 {
                    black_box(sys::cheap_syscall());
                }
                pulse.add(256);
            }
            Ok(())
        }))
    }
}

/// Creates a small tree of folders and files, and removes it
struct Files;

const DIRS: usize = 4;
const FILES_PER_DIR: usize = 16;

impl Workload for Files {
    fn def(&self) -> TestDef {
        TestDef { id: "files", title: "create and remove small files", unit: "files/s", per: 1.0, weight: 0.5, nominal: 5000.0 }
    }

    fn prepare(&self, cx: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        let base: PathBuf = cx.work_dir.join("files");
        std::fs::create_dir_all(&base)?;
        Ok(each(workers, move |thread, pulse| {
            let mut rng = Rng::new(0x66_696C_6573 ^ thread as u64);
            let mut content = vec![0_u8; 8 * KIB as usize];
            rng.fill(&mut content);
            let root = base.join(format!("worker-{thread}"));
            let result = (|| {
                while pulse.running() {
                    for dir in 0..DIRS {
                        let dir = root.join(format!("dir-{dir}"));
                        std::fs::create_dir_all(&dir)?;
                        for file in 0..FILES_PER_DIR {
                            // From 1 to 8 KiB
                            let len = KIB as usize + rng.below(7 * KIB + 1) as usize;
                            std::fs::write(dir.join(format!("file-{file}")), &content[..len])?;
                            // A file counts when it is there. Its removal is a part of the same work
                            pulse.add(1);
                        }
                    }
                    std::fs::remove_dir_all(&root)?;
                }
                Ok(())
            })();
            _ = std::fs::remove_dir_all(&root);
            result.map_err(|e: std::io::Error| BenchError::failed(&format!("cannot work with the files of {}", root.display()), e))
        }))
    }
}
