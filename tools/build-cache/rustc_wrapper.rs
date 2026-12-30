//! Cargo starts this instead of rustc and Clippy. It makes unoptimized builds of Puffkin's crates
//! faster: with unstable options, and by not compiling crates again that only depend on one whose
//! function bodies changed.
//!
//! Cargo compiles everything on top of a changed crate again. What those crates see of it is all in
//! its metadata, including the code of inline and generic functions. So if the new metadata only
//! differs from the last one in its hash and in the checksums of the source files, the crate gets its
//! old hash back. A crate whose own files, options and dependencies are the same as last time then
//! gets its last results again. Programs are always linked again.

use std::{
    env,
    ffi::OsString,
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    ops::Range,
    path::{Path, PathBuf},
    process::{Command, Stdio, exit},
    time::SystemTime,
};

const OPTIONS: [&str; 2] = [
    // Check on several threads.
    "-Zthreads=8",
    // Leave the folder out of the incremental data. Otherwise rustc throws the data away when
    // build_cache.py has copied it to another checkout.
    "-Zremap-cwd-prefix=.",
];

/// Metadata starts with a magic number, the position of its root and its length. The hash of the
/// crate and the version of the compiler follow.
const MAGIC: &[u8] = b"rust\0\0\0";
const CRATE_HASH: Range<usize> = 24..40;
const VERSION: usize = 41;

type Checksum = [u8; 16];

fn main() {
    let mut args = env::args_os().skip(1);
    let Some(compiler) = args.next() else {
        eprintln!("usage: rustc-wrapper <compiler> [arguments]");
        exit(1);
    };
    let args: Vec<OsString> = args.collect();

    let mut command = Command::new(&compiler);
    command.args(&args);
    let options = read_options(&args);
    let code = if is_puffkin_crate(&options) && !is_optimized(&options) {
        command.args(OPTIONS).env("RUSTC_BOOTSTRAP", "1");
        match Library::new(&compiler, &options) {
            Some(library) => library.build(&mut command),
            None => run(&mut command),
        }
    } else {
        run(&mut command)
    };
    match code {
        Ok(code) => exit(code),
        Err(error) => {
            eprintln!("could not run {}: {error}", compiler.display());
            exit(1);
        }
    }
}

fn run(command: &mut Command) -> io::Result<i32> {
    Ok(command.status()?.code().unwrap_or(1))
}

/// Cargo puts the arguments into a file when they are too long for a command line, as they are for
/// the largest crates. The file has one argument per line and is passed as `@path`.
fn read_options(args: &[OsString]) -> Vec<String> {
    let mut options = Vec::new();
    for arg in args {
        let arg = arg.to_string_lossy();
        match arg.strip_prefix('@').map(fs::read_to_string) {
            Some(Ok(file)) => options.extend(file.lines().map(str::to_owned)),
            _ => options.push(arg.into_owned()),
        }
    }
    options
}

fn is_puffkin_crate(options: &[String]) -> bool {
    value(options, "--crate-name").is_some_and(|name| name.starts_with("puffkin"))
}

fn is_optimized(options: &[String]) -> bool {
    options.iter().any(|option| option.contains("opt-level="))
}

fn value<'a>(options: &'a [String], name: &str) -> Option<&'a str> {
    options
        .windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].as_str())
}

/// A crate that is not linked, so its results only depend on the metadata of others.
struct Library<'a> {
    compiler: &'a OsString,
    options: &'a [String],
    metadata: PathBuf,
    /// What rustc writes: the metadata, the list of source files and, unless it only checks, the code.
    outputs: Vec<PathBuf>,
    source_list: PathBuf,
    /// Links to the outputs of the last build and what they were made from.
    kept: PathBuf,
}

impl<'a> Library<'a> {
    fn new(compiler: &'a OsString, options: &'a [String]) -> Option<Self> {
        let emit = options.iter().find_map(|o| o.strip_prefix("--emit="))?;
        let emit: Vec<&str> = emit.split(',').collect();
        let is_linked = emit.contains(&"link");
        if !emit.contains(&"metadata")
            || !emit.contains(&"dep-info")
            || (is_linked && value(options, "--crate-type") != Some("lib"))
        {
            return None;
        }
        let folder = Path::new(value(options, "--out-dir")?);
        let suffix = options
            .iter()
            .find_map(|o| o.strip_prefix("extra-filename="))?;
        let name = format!("{}{suffix}", value(options, "--crate-name")?);

        let metadata = folder.join(format!("lib{name}.rmeta"));
        let source_list = folder.join(format!("{name}.d"));
        let mut outputs = vec![metadata.clone(), source_list.clone()];
        if is_linked {
            outputs.push(folder.join(format!("lib{name}.rlib")));
        }
        Some(Self {
            compiler,
            options,
            metadata,
            outputs,
            source_list,
            kept: folder.join(format!("{name}.kept")),
        })
    }

    fn build(&self, command: &mut Command) -> io::Result<i32> {
        let last = Inputs::read(&self.kept.join("inputs"));
        if let Some(last) = &last
            && self
                .inputs(&self.kept(&self.source_list))
                .is_some_and(|now| now == *last)
            && self.restore().is_ok()
        {
            return Ok(0);
        }

        // If this build is interrupted, nothing may take what it leaves behind for complete.
        let _ = fs::remove_file(self.kept.join("inputs"));
        // The kept file is a link to it, and rustc must not write to that.
        let _ = fs::remove_file(&self.metadata);
        let started = SystemTime::now();
        let mut compiler = command.stderr(Stdio::piped()).spawn()?;
        let mut messages = Vec::new();
        let mut new_hash = None;
        if let Some(stderr) = compiler.stderr.take() {
            for line in BufReader::new(stderr).split(b'\n') {
                let mut line = line?;
                line.push(b'\n');
                if !line.starts_with(b"{\"$message_type\":\"artifact\"") {
                    messages.extend_from_slice(&line);
                } else if line.ends_with(b"\"emit\":\"metadata\"}\n") {
                    // Cargo starts the crates on top as soon as it reads this line.
                    new_hash = last.as_ref().and_then(|last| self.keep_hash(last));
                }
                io::stderr().write_all(&line)?;
            }
        }
        let code = compiler.wait()?.code().unwrap_or(1);
        if code != 0 {
            return Ok(code);
        }
        if let Some((header, old_hash)) = new_hash
            && let Some(library) = self.outputs.get(2)
        {
            replace_hash(library, &header, old_hash)?;
        }
        // Without it the next build is just a normal one.
        let _ = self.keep(&messages, started);
        Ok(0)
    }

    fn kept(&self, output: &Path) -> PathBuf {
        self.kept.join(output.extension().unwrap_or_default())
    }

    /// Gives the crate its last hash if nothing changed that other crates can see. Returns the hash
    /// and what is in front of it.
    fn keep_hash(&self, last: &Inputs) -> Option<(Vec<u8>, Checksum)> {
        let old = fs::read(self.kept(&self.metadata)).ok()?;
        let new = fs::read(&self.metadata).ok()?;
        let changed = changed_sources(last, &self.inputs(&self.source_list)?);
        if !has_header(&old) || !has_header(&new) || !is_same_interface(&old, &new, &changed) {
            return None;
        }
        let hash = old[CRATE_HASH].try_into().ok()?;
        let header = new[..CRATE_HASH.start].to_vec();
        replace_hash(&self.metadata, &header, hash).ok()?;
        Some((header, hash))
    }

    /// Everything the results depend on, as far as Cargo knows it as well.
    fn inputs(&self, source_list: &Path) -> Option<Inputs> {
        let folder = env::current_dir().ok()?;
        let folder = folder.to_str()?;
        let mut inputs = Inputs::default();

        let compiler = fs::metadata(self.compiler).ok()?;
        let mut options = format!("{:?} {:?}", self.compiler, compiler.modified().ok()?);
        for option in OPTIONS
            .into_iter()
            .chain(self.options.iter().map(String::as_str))
        {
            // Checkouts in different folders can use the same results.
            let _ = write!(options, "\n{}", option.replace(folder, "."));
        }
        for (name, value) in env::vars().filter(|(name, _)| is_input(name)) {
            let _ = write!(options, "\n{name}={}", value.replace(folder, "."));
        }
        inputs
            .others
            .push(("options".to_owned(), checksum(options.as_bytes())));

        for pair in self.options.windows(2).filter(|pair| pair[0] == "--extern") {
            if let Some((_, path)) = pair[1].split_once('=') {
                inputs
                    .others
                    .push((path.replace(folder, "."), dependency_hash(Path::new(path))?));
            }
        }
        let source_list = fs::read_to_string(source_list).ok()?;
        for variable in source_list
            .lines()
            .filter_map(|line| line.strip_prefix("# env-dep:"))
        {
            let name = variable.split('=').next()?;
            let value = env::var(name).map(|value| value.replace(folder, "."));
            inputs.others.push((
                format!("${name}"),
                checksum(format!("{value:?}").as_bytes()),
            ));
        }
        for path in source_files(&source_list) {
            let sum = checksum(&fs::read(&path).ok()?);
            inputs.sources.push((path.replace(folder, "."), sum));
        }
        Some(inputs)
    }

    fn restore(&self) -> io::Result<()> {
        let messages = fs::read(self.kept.join("messages"))?;
        for output in &self.outputs {
            let _ = fs::remove_file(output);
            fs::hard_link(self.kept(output), output)?;
            // Cargo compares the times with those of the dependencies.
            File::options()
                .append(true)
                .open(output)?
                .set_modified(SystemTime::now())?;
        }
        let path = self
            .metadata
            .to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let mut stderr = io::stderr().lock();
        writeln!(
            stderr,
            "{{\"$message_type\":\"artifact\",\"artifact\":\"{path}\",\"emit\":\"metadata\"}}"
        )?;
        stderr.write_all(&messages)
    }

    fn keep(&self, messages: &[u8], started: SystemTime) -> io::Result<()> {
        for path in source_files(&fs::read_to_string(&self.source_list)?) {
            if fs::metadata(path)?.modified()? >= started {
                return Err(io::Error::other("a file changed during the build"));
            }
        }
        let inputs = self
            .inputs(&self.source_list)
            .ok_or(io::ErrorKind::InvalidData)?;
        fs::create_dir_all(&self.kept)?;
        for output in &self.outputs {
            let kept = self.kept(output);
            let _ = fs::remove_file(&kept);
            fs::hard_link(output, kept)?;
        }
        fs::write(self.kept.join("messages"), messages)?;
        fs::write(self.kept.join("inputs"), inputs.to_string())
    }
}

/// Rustc lists each file once more as a target without anything it depends on.
fn source_files(source_list: &str) -> impl Iterator<Item = String> {
    source_list
        .lines()
        .filter_map(|line| line.strip_suffix(':'))
        .map(|path| path.replace("\\ ", " "))
}

/// Cargo passes the version, features and folders of a package in variables. The ones for the
/// terminal and for its own processes don't matter.
fn is_input(variable: &str) -> bool {
    variable.starts_with("CARGO_PKG_")
        || variable.starts_with("CARGO_MANIFEST_")
        || variable.starts_with("CLIPPY_")
        || variable == "OUT_DIR"
}

/// The hash in the metadata of a crate, which covers the hashes of its own dependencies.
fn dependency_hash(path: &Path) -> Option<Checksum> {
    let mut start = Vec::new();
    File::open(path)
        .ok()?
        .take(64)
        .read_to_end(&mut start)
        .ok()?;
    if has_header(&start) {
        start[CRATE_HASH].try_into().ok()
    } else {
        Some(checksum(&fs::read(path).ok()?))
    }
}

/// Another version of the compiler could put something else in front.
fn has_header(metadata: &[u8]) -> bool {
    metadata.starts_with(MAGIC)
        && metadata
            .get(VERSION..)
            .is_some_and(|rest| rest.starts_with(b"rustc "))
}

/// The checksums before and after, of all source files that are not the same any more.
fn changed_sources(last: &Inputs, now: &Inputs) -> Vec<(Checksum, Checksum)> {
    let changed = |(path, new): &(String, Checksum)| {
        let (_, old) = last.sources.iter().find(|(other, _)| other == path)?;
        (old != new).then_some((*old, *new))
    };
    now.sources.iter().filter_map(changed).collect()
}

/// Whether two versions of the metadata only differ in the hash of the crate and in the checksums of
/// changed source files. The hashes of its dependencies are in there as well and have to be the same:
/// a crate on top could use such a dependency only through this one.
fn is_same_interface(old: &[u8], new: &[u8], changed: &[(Checksum, Checksum)]) -> bool {
    if old.len() != new.len() || old[..CRATE_HASH.start] != new[..CRATE_HASH.start] {
        return false;
    }
    let mut position = CRATE_HASH.end;
    while let Some(difference) = first_difference(&old[position..], &new[position..]) {
        let difference = position + difference;
        // The checksums can have their first bytes in common.
        let first = position.max(difference.saturating_sub(size_of::<Checksum>() - 1));
        let end = (first..=difference)
            .map(|start| start..start + size_of::<Checksum>())
            .find(|range| {
                changed.iter().any(|(before, after)| {
                    old.get(range.clone()) == Some(before) && new.get(range.clone()) == Some(after)
                })
            });
        match end {
            Some(range) => position = range.end,
            None => return false,
        }
    }
    true
}

fn first_difference(old: &[u8], new: &[u8]) -> Option<usize> {
    const BLOCK: usize = 4096;
    let block = old
        .chunks(BLOCK)
        .zip(new.chunks(BLOCK))
        .position(|(old, new)| old != new)?
        * BLOCK;
    let byte = old[block..]
        .iter()
        .zip(&new[block..])
        .position(|(old, new)| old != new)?;
    Some(block + byte)
}

/// Replaces the hash behind the `header` in a file of metadata or in a library around it. A library
/// can already have the new one, because rustc copies the metadata while this program changes it.
fn replace_hash(path: &Path, header: &[u8], hash: Checksum) -> io::Result<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let mut buffer = vec![0; 1 << 20];
    let (mut start, mut filled) = (0, 0);
    loop {
        let read = file.read(&mut buffer[filled..])?;
        filled += read;
        if let Some(at) = buffer[..filled]
            .windows(header.len())
            .position(|bytes| bytes == header)
        {
            file.seek(SeekFrom::Start(start + (at + header.len()) as u64))?;
            return file.write_all(&hash);
        }
        if read == 0 {
            return Err(io::Error::other(format!(
                "no metadata in {}, build again",
                path.display()
            )));
        }
        // The header could continue in the next part.
        let rest = filled.min(header.len() - 1);
        buffer.copy_within(filled - rest..filled, 0);
        start += (filled - rest) as u64;
        filled = rest;
    }
}

/// The names of all inputs and their checksums.
#[derive(Default, PartialEq)]
struct Inputs {
    sources: Vec<(String, Checksum)>,
    others: Vec<(String, Checksum)>,
}

impl Inputs {
    fn read(path: &Path) -> Option<Self> {
        let parse = |line: &str| {
            let (sum, name) = line.split_once(' ')?;
            let sum = u128::from_str_radix(sum, 16).ok()?;
            Some((name.to_owned(), sum.to_be_bytes()))
        };
        let text = fs::read_to_string(path).ok()?;
        let (others, sources) = text.split_once("\n\n")?;
        Some(Self {
            sources: sources.lines().map(parse).collect::<Option<_>>()?,
            others: others.lines().map(parse).collect::<Option<_>>()?,
        })
    }
}

impl std::fmt::Display for Inputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (name, sum) in &self.others {
            writeln!(f, "{:032x} {name}", u128::from_be_bytes(*sum))?;
        }
        writeln!(f)?;
        for (name, sum) in &self.sources {
            writeln!(f, "{:032x} {name}", u128::from_be_bytes(*sum))?;
        }
        Ok(())
    }
}

/// MD5, because rustc puts it into the metadata for every source file.
fn checksum(data: &[u8]) -> Checksum {
    const SHIFTS: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    let constants: [u32; 64] =
        std::array::from_fn(|i| (((i + 1) as f64).sin().abs() * 4_294_967_296.0) as u32);
    let mut state = [0x6745_2301_u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut add = |block: &[u8]| {
        let words: [u32; 16] = std::array::from_fn(|i| {
            u32::from_le_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ])
        });
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (mixed, word) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sum = a
                .wrapping_add(mixed)
                .wrapping_add(constants[i])
                .wrapping_add(words[word]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(SHIFTS[i / 16][i % 4]));
        }
        for (part, new) in state.iter_mut().zip([a, b, c, d]) {
            *part = part.wrapping_add(new);
        }
    };
    let blocks = data.chunks_exact(64);
    let mut end = blocks.remainder().to_vec();
    blocks.for_each(&mut add);
    end.push(0x80);
    while end.len() % 64 != 56 {
        end.push(0);
    }
    end.extend_from_slice(&(data.len() as u64 * 8).to_le_bytes());
    end.chunks_exact(64).for_each(&mut add);
    let mut sum = Checksum::default();
    for (bytes, part) in sum.chunks_exact_mut(4).zip(state) {
        bytes.copy_from_slice(&part.to_le_bytes());
    }
    sum
}
