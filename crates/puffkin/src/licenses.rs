//! The licenses of Puffkin and of everything in it. They have to come with every copy.

use std::io::{self, ErrorKind, Write};

use flate2::read::GzDecoder;

const LICENSE: &str = include_str!("../../../LICENSE");
/// What `ci/licenses.py` has collected, or nothing in a build without that.
const LIBRARIES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/licenses.gz"));

pub fn print() -> io::Result<()> {
    match write(&mut io::stdout().lock()) {
        // Somebody has read enough, for example `head`.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

fn write(out: &mut impl Write) -> io::Result<()> {
    writeln!(
        out,
        "Puffkin is free software. Its source code: https://github.com/ModLabsCC/puffkin/tree/{}\n\n{LICENSE}",
        env!("GIT_HASH_FULL")
    )?;
    if LIBRARIES.is_empty() {
        writeln!(
            out,
            "This build does not contain the licenses of its libraries. ci/licenses.py collects them."
        )?;
    } else {
        io::copy(&mut GzDecoder::new(LIBRARIES), out)?;
    }
    out.flush()
}
