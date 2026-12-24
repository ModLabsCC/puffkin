use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::symbols::Symbols;

/// Nodes with a smaller share of the total are merged into their parent.
const MIN_SHARE: f64 = 0.0002;

/// Call trees that share one table of names.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TreeReport {
    pub names: Vec<String>,
    /// Callers come before the functions they call. A flat list, because JSON parsers
    /// refuse values nested as deeply as a call stack.
    pub nodes: Vec<Node>,
}

/// A function in one call path. The field names are short because there are many nodes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    /// Index into [`TreeReport::names`].
    pub n: u32,
    /// Index of the caller in [`TreeReport::nodes`]. Missing at the root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<u32>,
    /// Microseconds on a CPU, or bytes in an allocation tree.
    pub v: u64,
    /// Microseconds blocked.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub w: u64,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes the field by reference"
)]
const fn is_zero(value: &u64) -> bool {
    *value == 0
}

struct Name {
    text: String,
    location: Option<String>,
}

/// Names of functions and labels, each with a number.
pub struct Frames {
    symbols: Symbols,
    names: Vec<Name>,
    ids: FxHashMap<String, usize>,
}

/// Library code between two interesting functions. It would hide the callers in every stack.
fn is_plumbing(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "rayon::",
        "rayon_core::",
        "core::iter::",
        "core::ops::function::",
        "core::panic::unwind_safe::",
        "core::slice::iter::",
        "alloc::boxed::",
        "std::panic::",
        "std::panicking::",
        "std::rt::",
        "std::sys::backtrace::",
        "std::sys::thread::",
        "std::thread::",
        "tokio::runtime::",
        "tokio::task::",
        "__rust_",
        "__scrt_",
        "BaseThreadInitThunk",
        "RtlUserThreadStart",
        "invoke_main",
        "start_thread",
        "clone3",
        "__clone",
    ];
    let name = type_path(name).trim_start_matches('_');
    PREFIXES.iter().any(|prefix| {
        let prefix = prefix.trim_start_matches('_');
        name.starts_with(prefix)
    }) || name.contains(" as core::ops::function::Fn")
        || name.contains(" as rayon::iter::")
        || name.contains(" as rayon_core::")
}

/// Allocator entry points, which end every allocation stack.
fn is_allocator(name: &str) -> bool {
    let path = type_path(name);
    // Only the start counts: `alloc::alloc::Global` is a type parameter of many functions.
    [
        "puffkin_profiler::alloc::",
        "backtrace::",
        "alloc::alloc::",
        "alloc::raw_vec::",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
        || [
            "__rust_alloc",
            "__rust_realloc",
            "__rustc",
            "__rdl_",
            "__rg_",
        ]
        .iter()
        .any(|part| name.contains(part))
}

/// `<T as Trait>::method` and Windows' `enum2$<T>::method` start with the implementing type.
fn type_path(name: &str) -> &str {
    name.strip_prefix("enum2$")
        .unwrap_or(name)
        .trim_start_matches(['<', '&'])
}

/// Whether the function belongs to the standard library or one of its collections.
fn is_standard_library(name: &str) -> bool {
    let name = type_path(name);
    ["alloc::", "core::", "std::", "hashbrown::"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

impl Frames {
    pub fn new(symbols: Symbols) -> Self {
        Self {
            symbols,
            names: Vec::new(),
            ids: FxHashMap::default(),
        }
    }

    fn id(&mut self, text: &str, location: Option<&str>) -> usize {
        if let Some(id) = self.ids.get(text) {
            return *id;
        }
        let id = self.names.len();
        self.names.push(Name {
            text: text.to_owned(),
            location: location.map(str::to_owned),
        });
        self.ids.insert(text.to_owned(), id);
        id
    }

    /// The number of a node that is not a function.
    pub fn label(&mut self, text: &str) -> usize {
        self.id(text, None)
    }

    pub fn name(&self, id: usize) -> &str {
        &self.names[id].text
    }

    pub fn location(&self, id: usize) -> Option<&str> {
        self.names[id].location.as_deref()
    }

    pub fn coverage(&self) -> f64 {
        self.symbols.coverage()
    }

    /// The functions of a stack, innermost first, without the work of an unrelated job.
    ///
    /// A Rayon worker that waits for its own job runs whatever it can steal. The stolen job's
    /// frames sit on top of the waiting ones, which have nothing to do with it.
    fn functions(&mut self, stack: &[u64]) -> Vec<(String, Option<String>)> {
        let mut functions = Vec::new();
        let mut in_job = false;
        for address in stack {
            for function in self.symbols.resolve(*address) {
                if function.name.contains("wait_until_cold") && in_job {
                    return functions;
                }
                in_job |= function.name.contains("::job::") && function.name.contains("execute");
                functions.push((function.name.clone(), function.location.clone()));
            }
        }
        functions
    }

    /// Appends a stack to `path`, outermost function first.
    pub fn append(&mut self, stack: &[u64], path: &mut Vec<usize>) {
        let functions = self.functions(stack);
        for (depth, (name, location)) in functions.iter().enumerate().rev() {
            // The innermost function is where the time went, whatever it is.
            if depth == 0 || !is_plumbing(name) {
                path.push(self.id(name, location.as_deref()));
            }
        }
    }

    /// The innermost function of a path that is not from the standard library.
    pub fn allocating_function(&self, path: &[usize]) -> Option<usize> {
        path.iter()
            .rev()
            .copied()
            .find(|id| !is_standard_library(self.name(*id)))
    }

    /// Like [`append`](Self::append), but ends at the function that asked for the memory.
    pub fn append_allocation(&mut self, stack: &[u64], path: &mut Vec<usize>) {
        let functions = self.functions(stack);
        let caller = functions
            .iter()
            .rposition(|(name, _)| is_allocator(name))
            .map_or(0, |last| last + 1);
        for (name, location) in functions[caller..].iter().rev() {
            if !is_plumbing(name) {
                path.push(self.id(name, location.as_deref()));
            }
        }
    }
}

#[derive(Default)]
struct Building {
    values: [u64; 2],
    children: FxHashMap<usize, Self>,
}

/// Adds up values along paths.
#[derive(Default)]
pub struct Tree {
    root: Building,
}

impl Tree {
    pub fn add(&mut self, path: &[usize], values: [u64; 2]) {
        let add = |node: &mut Building| {
            node.values[0] += values[0];
            node.values[1] += values[1];
        };
        let mut node = &mut self.root;
        add(node);
        for step in path {
            node = node.children.entry(*step).or_default();
            add(node);
        }
    }

    pub fn finish(self, frames: &Frames) -> TreeReport {
        let total = self.root.values.iter().sum::<u64>();
        let min = (total as f64 * MIN_SHARE) as u64;
        let mut names = Vec::new();
        let mut nodes = Vec::new();
        let mut ids = FxHashMap::default();
        flatten(self.root.children, None, min, &mut nodes, &mut |id| {
            *ids.entry(id).or_insert_with(|| {
                names.push(frames.name(id).to_owned());
                names.len() as u32 - 1
            })
        });
        TreeReport { names, nodes }
    }
}

fn flatten(
    children: FxHashMap<usize, Building>,
    parent: Option<u32>,
    min: u64,
    nodes: &mut Vec<Node>,
    name: &mut impl FnMut(usize) -> u32,
) {
    let mut children: Vec<_> = children
        .into_iter()
        .filter(|(_, node)| node.values.iter().sum::<u64>() > min)
        .collect();
    children.sort_unstable_by_key(|(id, node)| {
        (std::cmp::Reverse(node.values.iter().sum::<u64>()), *id)
    });
    for (id, node) in children {
        let index = nodes.len() as u32;
        nodes.push(Node {
            n: name(id),
            p: parent,
            v: node.values[0],
            w: node.values[1],
        });
        flatten(node.children, Some(index), min, nodes, name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_merge_and_tiny_nodes_disappear() {
        let mut frames = Frames::new(Symbols::default());
        let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| frames.label(name));
        let mut tree = Tree::default();
        tree.add(&[a, b], [60_000, 0]);
        tree.add(&[a, c], [30_000, 10_000]);
        tree.add(&[a, d], [1, 0]);
        let report = tree.finish(&frames);
        assert_eq!(report.names, ["a", "b", "c"]);
        let nodes: Vec<_> = report
            .nodes
            .iter()
            .map(|node| (node.n, node.p, node.v, node.w))
            .collect();
        assert_eq!(
            nodes,
            [
                (0, None, 90_001, 10_000),
                (1, Some(0), 60_000, 0),
                (2, Some(0), 30_000, 10_000)
            ]
        );
    }

    #[test]
    fn an_allocator_type_parameter_is_not_an_allocator() {
        assert!(is_allocator(
            "alloc::raw_vec::RawVecInner<alloc::alloc::Global>::try_allocate_in"
        ));
        assert!(is_allocator(
            "<puffkin_profiler::alloc::ProfilingAllocator as core::alloc::global::GlobalAlloc>::alloc"
        ));
        assert!(!is_allocator(
            "puffkin_core::entity::collect<alloc::alloc::Global>"
        ));
    }

    #[test]
    fn library_glue_is_recognized() {
        assert!(is_plumbing("rayon_core::join::join_context::{{closure}}"));
        assert!(is_plumbing(
            "<rayon::iter::map::Map<I,F> as rayon::iter::ParallelIterator>::drive"
        ));
        assert!(is_plumbing("__rust_begin_short_backtrace"));
        assert!(is_plumbing(
            "enum2$<rayon_core::job::JobResult<tuple$<> > >::call"
        ));
        assert!(!is_plumbing("puffkin_core::world::World::tick"));
        assert!(!is_plumbing(
            "<puffkin_core::entity::mob::Zombie as EntityBase>::tick"
        ));
    }
}
