//! Everything a plugin can reach: its classes, those of the library, and their methods.
//!
//! All code is known, so what may run is found by following it from the entry points. A virtual
//! call reaches the methods of those classes that are created somewhere.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
    sync::Arc,
};

use crate::{
    Refusal,
    bytecode::{Body, Insn},
    class::{Class, Loadable, Member, NATIVE, Result},
    constants::{self, Places},
    dynamic, glue,
    plugin::{self, Description, Handler},
    types::{Signature, class_of_desc},
    wit::{Interface, PACKAGE},
};

use wit_parser::TypeId;

pub const OBJECT: &str = "java/lang/Object";
/// Holds what the converted code needs besides the plugin's own calls.
pub const VM: &str = "puffkin/Vm";
/// The helpers of [`VM`] that converted code may call anywhere.
pub const HELPERS: [(&str, &str); 10] = [
    ("noObject", "()V"),
    ("outOfBounds", "(II)V"),
    ("divideByZero", "()V"),
    ("negativeSize", "(I)V"),
    ("notA", "(Ljava/lang/Object;I)V"),
    ("wrongElement", "(Ljava/lang/Object;)V"),
    ("remainder", "(DD)D"),
    ("classOf", "(I)Ljava/lang/Class;"),
    ("notInitialized", "(I)V"),
    ("initializerFailed", "(Ljava/lang/Throwable;)V"),
];

/// Class files by name.
pub type Files = HashMap<String, Vec<u8>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClassId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MethodId(pub usize);

pub struct ClassInfo {
    pub class: Rc<Class>,
    pub parent: Option<ClassId>,
    pub interfaces: Vec<ClassId>,
    /// Whether an object of exactly this class can exist.
    pub created: bool,
    /// Its `<clinit>`, when something reaches it.
    pub initializer: Option<MethodId>,
    pub initialized: bool,
    /// Of the library rather than the plugin.
    pub known: bool,
    /// Set for an enum whose constants are only in the array with all of them.
    pub constants: Option<Places>,
}

impl ClassInfo {
    pub fn name(&self) -> &Arc<str> {
        &self.class.name
    }

    pub fn is_array(&self) -> bool {
        self.class.name.starts_with('[')
    }
}

pub struct MethodInfo {
    pub class: ClassId,
    pub name: Arc<str>,
    pub desc: Arc<str>,
    pub signature: Signature,
    pub is_static: bool,
    /// None for native methods of the library.
    pub body: Option<Body>,
}

/// The method a virtual call names: the class it names, and the method's name and type.
pub type Call = (ClassId, Arc<str>, Arc<str>);

pub struct Program<'a> {
    library: &'a Files,
    plugin: &'a Files,
    /// Methods of the real library classes that the library lacks.
    absent: &'a BTreeSet<String>,
    pub classes: Vec<ClassInfo>,
    names: HashMap<Arc<str>, ClassId>,
    pub methods: Vec<MethodInfo>,
    method_ids: HashMap<(ClassId, Arc<str>, Arc<str>), MethodId>,
    queue: Vec<MethodId>,
    /// The method each class that is created runs for a call.
    pub calls: BTreeMap<Call, BTreeMap<ClassId, MethodId>>,
    /// Static fields in use, by the class that has them.
    pub statics: BTreeSet<(ClassId, Arc<str>, Arc<str>)>,
    /// What is not known, each with the place that needs it.
    missing: BTreeMap<String, String>,
    pub made: usize,
    /// What the classes in `wit` stand for.
    pub interface: Option<&'a Interface>,
    /// The kinds of handles in use.
    pub resources: Vec<TypeId>,
    pub description: Option<&'a Description>,
    pub handlers: Vec<Handler>,
    /// The classes with handlers, and which are theirs.
    pub listeners: Vec<(ClassId, std::ops::Range<usize>)>,
}

impl<'a> Program<'a> {
    pub fn new(
        library: &'a Files,
        plugin: &'a Files,
        absent: &'a BTreeSet<String>,
        interface: Option<&'a Interface>,
    ) -> Self {
        Self {
            library,
            plugin,
            absent,
            classes: Vec::new(),
            names: HashMap::new(),
            methods: Vec::new(),
            method_ids: HashMap::new(),
            queue: Vec::new(),
            calls: BTreeMap::new(),
            statics: BTreeSet::new(),
            missing: BTreeMap::new(),
            made: 0,
            interface,
            resources: Vec::new(),
            description: None,
            handlers: Vec::new(),
            listeners: Vec::new(),
        }
    }

    pub fn info(&self, id: ClassId) -> &ClassInfo {
        &self.classes[id.0]
    }

    pub fn known_class(&self, name: &str) -> Option<ClassId> {
        self.names.get(name).copied()
    }

    /// The class `name`, or the type of an array.
    pub fn class(&mut self, name: &str) -> Result<ClassId> {
        if let Some(id) = self.names.get(name) {
            return Ok(*id);
        }
        if let Some(element) = name.strip_prefix('[') {
            // Fails when the class of the elements is not known
            if element.starts_with(['L', '[']) {
                self.class(class_of_desc(element))?;
            }
            let interfaces = vec!["java/lang/Cloneable".into(), "java/io/Serializable".into()];
            return self.add(Class::made(name.into(), OBJECT.into(), interfaces), true);
        }
        if name.starts_with(PACKAGE)
            && let Some(class) = self.interface.and_then(|interface| interface.made(name))
        {
            return self.add(class, true);
        }
        let (bytes, known) = match (self.library.get(name), self.plugin.get(name)) {
            (Some(bytes), _) => (bytes, true),
            (None, Some(bytes)) => (bytes, false),
            (None, None) => return Err(Refusal::new(name.replace('/', "."))),
        };
        let class = Class::parse(bytes)?;
        if *class.name != *name {
            return Err(Refusal::new(format!("{name}.class holds {}", class.name)));
        }
        self.add(class, known)
    }

    pub fn add(&mut self, class: Class, known: bool) -> Result<ClassId> {
        let parent = match &*class.super_name {
            "" => None,
            name => Some(self.class(name)?),
        };
        let interfaces = class.interfaces.iter().map(|name| self.class(name));
        let interfaces = interfaces.collect::<Result<_>>()?;
        let id = ClassId(self.classes.len());
        self.names.insert(class.name.clone(), id);
        self.classes.push(ClassInfo {
            class: Rc::new(class),
            parent,
            interfaces,
            created: false,
            initializer: None,
            initialized: false,
            known,
            constants: None,
        });
        if !known {
            self.check_overrides(id);
        }
        Ok(id)
    }

    /// Notes methods of a plugin's class that the server would call, were they known.
    fn check_overrides(&mut self, id: ClassId) {
        let class = self.info(id).class.clone();
        let mut ancestors = self.ancestors(id);
        ancestors.retain(|ancestor| self.info(*ancestor).known);
        for method in &class.methods {
            if method.is_static() || method.is_private() || method.name.starts_with('<') {
                continue;
            }
            for ancestor in &ancestors {
                let name = self.info(*ancestor).name();
                let member = format!("{name}.{}{}", method.name, method.desc);
                if self.absent.contains(&member) {
                    let place = format!("{}.{}", class.name, method.name);
                    self.missing.insert(member, place);
                }
            }
        }
    }

    /// The class and everything it extends or implements.
    pub fn ancestors(&self, id: ClassId) -> Vec<ClassId> {
        let mut found = vec![id];
        let mut next = 0;
        while let Some(id) = found.get(next).copied() {
            let info = self.info(id);
            for above in info.parent.iter().chain(&info.interfaces) {
                if !found.contains(above) {
                    found.push(*above);
                }
            }
            next += 1;
        }
        found
    }

    pub fn is_subclass(&self, id: ClassId, of: ClassId) -> bool {
        if id == of {
            return true;
        }
        let (name, of_name) = (self.info(id).name(), self.info(of).name());
        if let (Some(a), Some(b)) = (name.strip_prefix('['), of_name.strip_prefix('[')) {
            let element = |desc| self.names.get(class_of_desc(desc)).copied();
            return a == b
                || match (element(a), element(b)) {
                    (Some(a), Some(b)) => self.is_subclass(a, b),
                    _ => false,
                };
        }
        self.ancestors(id).contains(&of)
    }

    fn package(&self, id: ClassId) -> Option<&str> {
        self.info(id).name().rsplit_once('/').map(|(name, _)| name)
    }

    /// The method that class `id` has or inherits, without `abstract` ones when `real`.
    fn find(&self, id: ClassId, name: &str, desc: &str, real: bool) -> Option<ClassId> {
        let fits = |id: &ClassId| {
            let method = self.info(*id).class.method(name, desc);
            method.is_some_and(|method| !(real && method.is_abstract()))
        };
        let mut class = Some(id);
        while let Some(id) = class {
            if fits(&id) {
                return Some(id);
            }
            class = self.info(id).parent;
        }
        let found: Vec<ClassId> = self.ancestors(id).into_iter().filter(fits).collect();
        // The one no other overrides
        let is_overridden = |id: &ClassId| {
            let mut others = found.iter().filter(|other| *other != id);
            others.any(|other| self.is_subclass(*other, *id))
        };
        found.iter().copied().find(|id| !is_overridden(id))
    }

    /// The method an object of class `id` runs for one that `declared` has.
    fn select(&self, id: ClassId, declared: ClassId, name: &str, desc: &str) -> Option<ClassId> {
        let method = self.info(declared).class.method(name, desc)?;
        if method.is_of_package() && !self.info(declared).class.is_interface() {
            let mut class = Some(id);
            while let Some(id) = class {
                let found = self.info(id).class.method(name, desc);
                if found.is_some_and(|m| !m.is_static() && !m.is_abstract())
                    && self.package(id) == self.package(declared)
                {
                    return Some(id);
                }
                class = self.info(id).parent;
            }
            return None;
        }
        self.find(id, name, desc, true)
    }

    pub fn field(&mut self, member: &Member) -> Result<ClassId> {
        let class = self.class(&member.class)?;
        for id in self.ancestors(class) {
            let fields = &self.info(id).class.fields;
            let mut names = fields.iter().map(|field| (&field.name, &field.desc));
            if names.any(|field| field == (&member.name, &member.desc)) {
                return Ok(id);
            }
        }
        Err(unknown(member))
    }

    /// The method a call names, by the class that has it.
    pub fn resolve(&mut self, member: &Member) -> Result<ClassId> {
        let class = self.class(&member.class)?;
        self.find(class, &member.name, &member.desc, false)
            .ok_or_else(|| unknown(member))
    }

    /// The method `super.name()` runs.
    pub fn resolve_special(&mut self, caller: ClassId, member: &Member) -> Result<ClassId> {
        let class = self.class(&member.class)?;
        let is_super = &*member.name != "<init>"
            && class != caller
            && !self.info(class).class.is_interface()
            && self.is_subclass(caller, class);
        let from = match self.info(caller).parent {
            Some(parent) if is_super => parent,
            _ => class,
        };
        self.find(from, &member.name, &member.desc, true)
            .ok_or_else(|| unknown(member))
    }

    pub fn method_id(&self, class: ClassId, name: &str, desc: &str) -> Option<MethodId> {
        let key = (class, name.into(), desc.into());
        self.method_ids.get(&key).copied()
    }

    /// Marks a method as in use.
    pub fn reach(&mut self, class: ClassId, name: &str, desc: &str) -> Result<MethodId> {
        let key = (class, name.into(), desc.into());
        if let Some(id) = self.method_ids.get(&key) {
            return Ok(*id);
        }
        let owner = self.info(class).class.clone();
        let method = owner.method(name, desc).ok_or_else(|| {
            Refusal::new(format!("{}.{name}{desc}", owner.name.replace('/', ".")))
        })?;
        let mut body = match &method.code {
            Some(code) => Some(Body::decode(&owner, code)?),
            None if method.access & NATIVE != 0 && self.info(class).known => None,
            None => return Err(Refusal::new(format!("native code in {}", owner.name))),
        };
        if name == "<clinit>" && self.info(class).known {
            let places = body
                .as_mut()
                .and_then(|body| constants::shorten(&owner, body));
            self.classes[class.0].constants = places;
        }
        let id = MethodId(self.methods.len());
        self.methods.push(MethodInfo {
            class,
            name: key.1.clone(),
            desc: key.2.clone(),
            signature: Signature::parse(desc)?,
            is_static: method.is_static(),
            body,
        });
        let is_native = self.methods[id.0].body.is_none();
        self.method_ids.insert(key, id);
        self.queue.push(id);
        if is_native && owner.name.starts_with(PACKAGE) {
            glue::reach_native(self, &owner.name, name, desc)?;
        }
        Ok(id)
    }

    pub fn reach_member(&mut self, class: &str, name: &str, desc: &str) -> Result<MethodId> {
        let id = self.class(class)?;
        self.reach(id, name, desc)
    }

    /// Marks a class as initialized somewhere, which runs its `<clinit>`.
    pub fn initialize(&mut self, id: ClassId) -> Result<()> {
        if self.info(id).initialized {
            return Ok(());
        }
        self.classes[id.0].initialized = true;
        if let Some(parent) = self.info(id).parent {
            self.initialize(parent)?;
        }
        if self.info(id).class.method("<clinit>", "()V").is_some() {
            self.classes[id.0].initializer = Some(self.reach(id, "<clinit>", "()V")?);
        }
        Ok(())
    }

    /// Marks that objects of the class exist.
    pub fn create(&mut self, id: ClassId) -> Result<()> {
        if self.info(id).created {
            return Ok(());
        }
        self.classes[id.0].created = true;
        let calls: Vec<_> = self.calls.keys().cloned().collect();
        for call in calls {
            self.link(&call, id)?;
        }
        plugin::reach_listener(self, id)
    }

    /// Marks a virtual call, by the class it names.
    pub fn call(&mut self, class: ClassId, name: &str, desc: &str) -> Result<()> {
        let call = (class, Arc::from(name), Arc::from(desc));
        if self.calls.contains_key(&call) {
            return Ok(());
        }
        self.calls.insert(call.clone(), BTreeMap::new());
        for id in (0..self.classes.len()).map(ClassId) {
            if self.info(id).created {
                self.link(&call, id)?;
            }
        }
        Ok(())
    }

    fn link(&mut self, call: &Call, id: ClassId) -> Result<()> {
        let (class, name, desc) = call;
        if !self.is_subclass(id, *class) {
            return Ok(());
        }
        let declared = self.find(*class, name, desc, false);
        let owner = declared.and_then(|declared| self.select(id, declared, name, desc));
        let owner = owner.ok_or_else(|| {
            let class = self.info(id).name().replace('/', ".");
            Refusal::new(format!("{class}.{name}{desc}"))
        })?;
        let method = self.reach(owner, name, desc)?;
        if let Some(targets) = self.calls.get_mut(call) {
            targets.insert(id, method);
        }
        Ok(())
    }

    /// Follows everything reached so far, and what that reaches.
    pub fn follow(&mut self) -> Result<()> {
        while let Some(id) = self.queue.pop() {
            let mut body = self.methods[id.0].body.take();
            if let Some(body) = &mut body {
                let place = format!(
                    "{}.{}",
                    self.info(self.methods[id.0].class).name(),
                    self.methods[id.0].name
                );
                for insn in &mut body.insns {
                    if let Err(reason) = self.visit(id, insn) {
                        self.missing
                            .entry(reason.0)
                            .or_insert_with(|| place.clone());
                    }
                }
                for class in body.handlers.iter().filter_map(|h| h.class.as_ref()) {
                    if let Err(reason) = self.class(class) {
                        self.missing
                            .entry(reason.0)
                            .or_insert_with(|| place.clone());
                    }
                }
            }
            self.methods[id.0].body = body;
        }
        if self.missing.is_empty() {
            return Ok(());
        }
        Err(Refusal(
            self.missing
                .iter()
                .map(|(what, place)| format!("{what} (in {place})"))
                .collect::<Vec<_>>()
                .join("\n"),
        ))
    }

    fn visit(&mut self, id: MethodId, insn: &mut Insn) -> Result<()> {
        let caller = self.methods[id.0].class;
        if let Insn::InvokeDynamic(site) = insn {
            *insn = Insn::InvokeStatic(dynamic::expand(self, caller, site)?);
        }
        match insn {
            Insn::New(name) => {
                let class = self.class(name)?;
                self.initialize(class)?;
                self.create(class)?;
            }
            Insn::NewArray(desc, _) => {
                let mut desc = desc.clone();
                while desc.starts_with('[') {
                    let class = self.class(&desc)?;
                    self.create(class)?;
                    desc = desc[1..].into();
                }
            }
            Insn::CheckCast(name) | Insn::InstanceOf(name) | Insn::Const(Loadable::Class(name)) => {
                self.class(name)?;
                if matches!(insn, Insn::Const(_)) {
                    self.use_class_objects()?;
                }
            }
            Insn::Const(Loadable::Text(_)) => {
                let string = self.class("java/lang/String")?;
                self.create(string)?;
                let array = self.class("[C")?;
                self.create(array)?;
            }
            Insn::Const(Loadable::MethodType(_) | Loadable::Handle(..)) => {
                return Err(Refusal::new("a method handle"));
            }
            Insn::GetField(member) | Insn::PutField(member) => {
                self.field(member)?;
            }
            Insn::GetStatic(member) | Insn::PutStatic(member) => {
                let class = self.field(member)?;
                self.initialize(class)?;
                let info = self.info(class);
                let member = match &info.constants {
                    Some(places) if places.contains_key(&member.name) => {
                        &constants::values(info.name())
                    }
                    _ => member,
                };
                self.statics
                    .insert((class, member.name.clone(), member.desc.clone()));
            }
            Insn::InvokeStatic(member) => {
                let class = self.resolve(member)?;
                self.initialize(class)?;
                self.reach(class, &member.name, &member.desc)?;
            }
            Insn::InvokeSpecial(member) => {
                let class = self.resolve_special(caller, member)?;
                self.reach(class, &member.name, &member.desc)?;
            }
            Insn::InvokeVirtual(member) => {
                if is_array_copy(member) {
                    return Ok(());
                }
                let declared = self.resolve(member)?;
                let class = self.class(&member.class)?;
                let method = self.info(declared).class.method(&member.name, &member.desc);
                if method.is_some_and(super::class::Method::is_private) {
                    self.reach(declared, &member.name, &member.desc)?;
                } else {
                    self.call(class, &member.name, &member.desc)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn use_class_objects(&mut self) -> Result<()> {
        let class = self.class("java/lang/Class")?;
        self.create(class)
    }

    /// Every class whose objects can be cast to `of`.
    pub fn created_subclasses(&self, of: ClassId) -> Vec<ClassId> {
        (0..self.classes.len())
            .map(ClassId)
            .filter(|id| self.info(*id).created && self.is_subclass(*id, of))
            .collect()
    }
}

/// `clone()` of an array, which every array type has of its own.
pub fn is_array_copy(member: &Member) -> bool {
    member.class.starts_with('[') && &*member.name == "clone"
}

fn unknown(member: &Member) -> Refusal {
    Refusal::new(format!(
        "{}.{}{}",
        member.class.replace('/', "."),
        member.name,
        member.desc
    ))
}
