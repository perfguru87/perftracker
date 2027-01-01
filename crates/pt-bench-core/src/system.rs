//! What the report tells about the place where the tests run
use std::path::Path;

use pt_bench_sdk::models::Environment;
use sysinfo::{CpuRefreshKind, Disks, System};

use crate::target::cpus;

/// The facts about this computer, and about the folder of the files of the tests
#[must_use]
pub fn environment(work_dir: &Path) -> Environment {
    let mut system = System::new();
    system.refresh_memory();
    system.refresh_cpu_specifics(CpuRefreshKind::nothing());
    let os = match (System::long_os_version(), System::name()) {
        (Some(long), _) => long,
        (None, Some(name)) => name,
        (None, None) => std::env::consts::OS.to_owned(),
    };
    let cpu_model = system.cpus().first().map(|cpu| cpu.brand().trim().to_owned()).filter(|b| !b.is_empty());
    let (work_dir_filesystem, work_dir_free_bytes) = disk_of(work_dir).unzip();
    Environment {
        hostname: System::host_name().unwrap_or_else(|| "localhost".into()),
        os,
        kernel: System::kernel_version().unwrap_or_default(),
        arch: System::cpu_arch(),
        cpu_model: cpu_model.or_else(arm_model).unwrap_or_else(|| "unknown CPU".into()),
        cpus: cpus(),
        cpus_logical: system.cpus().len().max(1) as u32,
        cpus_physical: System::physical_core_count().map(|n| n as u32),
        memory_bytes: system.total_memory(),
        memory_available_bytes: system.available_memory(),
        swap_bytes: system.total_swap(),
        virtualization: virtualization(),
        container: container(),
        work_dir: work_dir.display().to_string(),
        work_dir_filesystem,
        work_dir_free_bytes,
    }
}

/// The file system and the free bytes of the disk that has the folder: the one with the longest mount point above it
fn disk_of(dir: &Path) -> Option<(String, u64)> {
    let dir = dir.canonicalize().ok()?;
    let disks = Disks::new_with_refreshed_list();
    let disk = disks.list().iter().filter(|d| dir.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().as_os_str().len())?;
    Some((disk.file_system().to_string_lossy().into_owned(), disk.available_space()))
}

/// The name of the hypervisor, if the CPU or the system tells that there is one
fn virtualization() -> Option<String> {
    hypervisor_of_cpu().or_else(hypervisor_of_system)
}

#[cfg(target_arch = "x86_64")]
fn hypervisor_of_cpu() -> Option<String> {
    use std::arch::x86_64::__cpuid;
    // The bit 31 of ECX of the leaf 1 is set only by hypervisors. Then the leaf 0x40000000 has the name
    #[allow(unused_unsafe)]
    let (features, name) = unsafe { (__cpuid(1), __cpuid(0x4000_0000)) };
    if features.ecx & (1 << 31) == 0 {
        return None;
    }
    let bytes: Vec<u8> = [name.ebx, name.ecx, name.edx].iter().flat_map(|r| r.to_le_bytes()).collect();
    let id = String::from_utf8_lossy(&bytes).trim_matches(['\0', ' ']).to_owned();
    Some(
        match id.as_str() {
            "KVMKVMKVM" => "KVM",
            "Microsoft Hv" => "Hyper-V",
            "VMwareVMware" => "VMware",
            "XenVMMXenVMM" => "Xen",
            "VBoxVBoxVBox" => "VirtualBox",
            "TCGTCGTCGTCG" => "QEMU",
            "prl hyperv" | " lrpepyh  vr" => "Parallels",
            "bhyve bhyve" => "bhyve",
            "ACRNACRNACRN" => "ACRN",
            "" => "a hypervisor",
            other => other,
        }
        .to_owned(),
    )
}

#[cfg(not(target_arch = "x86_64"))]
fn hypervisor_of_cpu() -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
fn hypervisor_of_system() -> Option<String> {
    let read = |path: &str| std::fs::read_to_string(path).ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    if let Some(kind) = read("/sys/hypervisor/type") {
        return Some(kind);
    }
    let vendor = read("/sys/class/dmi/id/sys_vendor").unwrap_or_default();
    let product = read("/sys/class/dmi/id/product_name").unwrap_or_default();
    let known = [
        ("QEMU", "QEMU"),
        ("KVM", "KVM"),
        ("VMware", "VMware"),
        ("VirtualBox", "VirtualBox"),
        ("innotek", "VirtualBox"),
        ("Xen", "Xen"),
        ("Microsoft Corporation Virtual", "Hyper-V"),
        ("Amazon EC2", "Amazon EC2"),
        ("Google Compute Engine", "Google Compute Engine"),
        ("Parallels", "Parallels"),
        ("Apple Virtualization", "Apple Virtualization"),
    ];
    let both = format!("{vendor} {product}");
    known.iter().find(|(text, _)| both.contains(text)).map(|(_, name)| (*name).to_owned())
}

#[cfg(target_vendor = "apple")]
fn hypervisor_of_system() -> Option<String> {
    let mut present: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    // SAFETY: the name ends with a zero, and the buffer has the size that is passed
    let result =
        unsafe { libc::sysctlbyname(c"kern.hv_vmm_present".as_ptr(), (&raw mut present).cast(), &raw mut size, std::ptr::null_mut(), 0) };
    (result == 0 && present != 0).then(|| "a hypervisor".to_owned())
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn hypervisor_of_system() -> Option<String> {
    None
}

/// What kind of a container the process is in
#[cfg(target_os = "linux")]
fn container() -> Option<String> {
    if std::env::var_os("KUBERNETES_SERVICE_HOST").is_some() {
        return Some("kubernetes".into());
    }
    if Path::new("/.dockerenv").exists() {
        return Some("docker".into());
    }
    if Path::new("/run/.containerenv").exists() {
        return Some("podman".into());
    }
    let cgroup = std::fs::read_to_string("/proc/1/cgroup").unwrap_or_default();
    ["docker", "kubepods", "lxc", "containerd"].iter().find(|name| cgroup.contains(**name)).map(|name| (*name).to_owned())
}

#[cfg(not(target_os = "linux"))]
fn container() -> Option<String> {
    None
}

/// Linux on ARM has no name of the CPU, only the numbers of who made it and of its model
fn arm_model() -> Option<String> {
    let info = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    arm_model_of(&info)
}

fn arm_model_of(cpuinfo: &str) -> Option<String> {
    let value = |key: &str| cpuinfo.lines().find_map(|line| line.strip_prefix(key)?.trim_start().strip_prefix(':').map(str::trim));
    Some(format!("ARM CPU, implementer {}, part {}", value("CPU implementer")?, value("CPU part")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_knows_the_computer() {
        let dir = tempfile::tempdir().unwrap();
        let env = environment(dir.path());
        assert!(env.cpus >= 1 && env.cpus_logical >= env.cpus, "{env:?}");
        assert!(env.memory_bytes > 0 && env.memory_available_bytes <= env.memory_bytes, "{env:?}");
        assert!(!env.hostname.is_empty() && !env.os.is_empty() && !env.arch.is_empty(), "{env:?}");
        assert!(env.work_dir_free_bytes.is_some_and(|free| free > 0), "{env:?}");
    }

    #[test]
    fn an_arm_cpu_of_linux_has_numbers_for_a_name() {
        let cpuinfo = "processor\t: 0\nBogoMIPS\t: 48.00\nCPU implementer\t: 0x61\nCPU architecture: 8\nCPU part\t: 0x000\n";
        assert_eq!(arm_model_of(cpuinfo).as_deref(), Some("ARM CPU, implementer 0x61, part 0x000"));
        assert_eq!(arm_model_of("model name\t: Some CPU\n"), None);
    }
}
