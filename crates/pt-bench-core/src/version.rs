use pt_bench_sdk::models::{Algorithm, VersionInfo};

/// It changes when a test, its data, its unit, a nominal score, a weight or a version of an algorithm changes. The results of
/// two programs with the same benchmark version can be compared
pub const BENCHMARK_VERSION: &str = "1.0";

/// What does the work of the tests: (name, crate, version). `Cargo.toml` has the same versions, a test checks it
const ALGORITHMS: [(&str, &str, &str); 9] = [
    ("gzip", "miniz_oxide", "0.9.1"),
    ("crc32", "crc32fast", "1.5.6"),
    ("blowfish", "blowfish", "0.10.0"),
    ("cbc", "cbc", "0.2.1"),
    ("rsa", "rsa", "0.10.0"),
    ("random numbers of rsa", "rand_core", "0.10.1"),
    ("md5", "md-5", "0.11.0"),
    ("sha256", "sha2", "0.11.3"),
    ("json", "serde_json", "1.0.157"),
];

#[must_use]
pub fn version() -> VersionInfo {
    VersionInfo {
        name: "pt-bench".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        benchmark: BENCHMARK_VERSION.into(),
        target: env!("PT_BENCH_TARGET").into(),
        rustc: env!("PT_BENCH_RUSTC").into(),
        profile: if cfg!(debug_assertions) { "debug" } else { "release" }.into(),
        algorithms: ALGORITHMS
            .iter()
            .map(|(name, implementation, version)| Algorithm {
                name: (*name).into(),
                implementation: (*implementation).into(),
                version: (*version).into(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_fixes_the_versions_of_the_algorithms() {
        let manifest = include_str!("../Cargo.toml");
        for (_, name, version) in ALGORITHMS {
            let exact = format!("\"={version}\"");
            let found = manifest.lines().any(|line| line.starts_with(&format!("{name} = ")) && line.contains(&exact));
            assert!(found, "Cargo.toml must have {name} = {exact}");
        }
        let pinned = manifest.lines().filter(|line| line.contains("\"=")).count();
        assert_eq!(pinned, ALGORITHMS.len(), "every fixed version must be in ALGORITHMS");
    }

    #[test]
    fn it_tells_what_it_is() {
        let v = version();
        assert_eq!(v.benchmark, BENCHMARK_VERSION);
        assert!(v.rustc.starts_with("rustc ") && !v.target.is_empty() && !v.version.is_empty());
    }
}
