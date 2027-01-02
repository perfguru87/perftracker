//! Shows a run while it goes
use std::io::Write;

use pt_bench_core::render::text;
use pt_bench_core::{Event, Observer};

/// Prints the pieces of the report as they come. The text goes to the standard output, or to the standard error when the
/// standard output gets a document
pub struct View {
    quiet: bool,
    to_stderr: bool,
}

impl View {
    pub const fn new(quiet: bool, to_stderr: bool) -> Self {
        Self { quiet, to_stderr }
    }

    pub fn print(&self, piece: &str) {
        if self.quiet {
            return;
        }
        // A closed pipe is not a reason to stop a run
        if self.to_stderr {
            let mut out = std::io::stderr().lock();
            _ = out.write_all(piece.as_bytes()).and_then(|()| out.flush());
        } else {
            let mut out = std::io::stdout().lock();
            _ = out.write_all(piece.as_bytes()).and_then(|()| out.flush());
        }
    }

    /// A line after the report. It never goes into a document
    pub fn note(&self, line: &str) {
        if !self.quiet {
            eprintln!("{line}");
        }
    }
}

impl Observer for View {
    fn on(&self, event: &Event<'_>) {
        match event {
            Event::Started { version, environment } => self.print(&(text::version(version) + &text::environment(environment))),
            Event::Listening { seconds } => self.print(&text::listening(*seconds)),
            Event::NoiseSample(sample) => self.print(&text::noise_sample(sample)),
            Event::Noise(noise) => self.print(&text::noise_verdict(noise)),
            Event::GroupStarted(group) => self.print(&text::group_head(group)),
            Event::TestStarted(test) => self.print(&text::test_label(test)),
            Event::Measured { measurement, .. } => self.print(&text::cell(measurement)),
            Event::TestFinished(test) => self.print(&text::test_tail(test)),
            Event::GroupFinished(_) => {}
            Event::Finished(report) => self.print(&(text::scores(&report.groups) + &text::end(report))),
        }
    }
}
