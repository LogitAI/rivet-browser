//! Finds the values of a row in one browser build, from that build's own binary alone.
//!
//! Each value has a description in `rows/descriptions.json`, written from Chromium's public
//! source: the class name its `ui::metadata` gives a views class, the name a `TRACE_EVENT` gives a
//! function, a slot that a public header's declaration order gives, the order of the calls a
//! function's source makes, and the readers of `row_recipe`. A description names the source file and the release tag it was written from. No
//! other build is read, and no address of another row is used as an answer.
//!
//! Every step must leave exactly one candidate. A step that leaves none, or more than one, gives
//! no value, and the value is reported as not found with the reason. A description may list
//! variations, such as a trace name before and after a rename, and every variation is tried on
//! every build: the candidates of all of them together must still be exactly one.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chrome_build::PeFile;
use crate::{row_class, row_recipe, x64};

/// The checked-in descriptions.
pub const DESCRIPTIONS: &str = include_str!("../rows/descriptions.json");

/// The version of the description format this finder reads.
pub const SCHEMA: u32 = 1;

/// How many slots of a class table are read at most.
const TABLE_SLOTS: u32 = 512;
/// How far a function body is read for its calls.
const BODY_MOST: u32 = 0x4000;
/// How many parts a chain of moved function parts may have before it counts as broken.
const PATH_DEPTH: usize = 32;
/// How far a function body is read for its instructions other than calls.
const WALK_MOST: u32 = 0x6000;
/// How far a function the exception table does not list is read, up to its padding.
const LEAF_MOST: u32 = 0x400;
/// How many functions one level of callers may hold. A wider level has spread into code that has
/// nothing to do with where it started.
const LEVEL_MOST: usize = 64;

/// The description file.
#[derive(Debug, Clone, Deserialize)]
pub struct Descriptions {
    pub schema: u32,
    pub values: Vec<Description>,
}

/// How to find one value of a row.
#[derive(Debug, Clone, Deserialize)]
pub struct Description {
    /// The value's path in a row: `frame.<field>` for the frame part, `<section>.<field>` for the
    /// build part. A path that starts with `_` is a step other values use and not a row value.
    pub path: String,
    /// The public Chromium source files the description was written from.
    pub source: Vec<String>,
    /// The Chromium release tag of those files.
    pub tag: String,
    /// Why the description reads the build this way, in a sentence.
    #[serde(default)]
    pub note: String,
    #[serde(flatten)]
    pub how: How,
}

/// The ways a value is found.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum How {
    /// The class table of a views class, by the class names `METADATA_HEADER` gives it. With a
    /// slot, the function in that slot of the table.
    Class {
        names: Vec<String>,
        #[serde(default)]
        part: Part,
        #[serde(default)]
        slot: Option<u32>,
    },
    /// The function that uses one of the texts, such as a `TRACE_EVENT` name, then the steps.
    Trace {
        texts: Vec<String>,
        /// Texts the function must use as well, such as a histogram beside a user action.
        #[serde(default)]
        also: Vec<String>,
        /// Where a static keeps a pointer to its name, such as the second word of a
        /// `ui::ClassProperty` key. With it, the function uses the static that names one of the
        /// texts, not the text itself.
        #[serde(default)]
        named_static: Option<u32>,
        /// Leaves out every function a class table holds, so an override that uses the text too
        /// does not count.
        #[serde(default)]
        outside_tables: bool,
        /// When more than one function is left, takes the smallest when every other one is at
        /// least this many times its size: a function that only does what the text marks is
        /// smaller than the ones that inline it and do more.
        #[serde(default)]
        smallest_lead: Option<u32>,
        #[serde(default)]
        steps: Vec<Step>,
    },
    /// The class table that holds the function another value found at the slot.
    TableOf { function: String, slot: u32 },
    /// The function at a slot of a class table another value found.
    TableSlot { table: String, slot: u32 },
    /// The slot of a function in a class table, both found by other values.
    SlotOf { table: String, function: String },
    /// The slot in which every class table that holds a function another value found holds it. A
    /// virtual function a base class declares sits in the same slot of the table of every class
    /// that inherits it, so the tables agree, and no one class has to be told from its subclasses.
    /// See `Finder::slot_held`.
    SlotHeld { function: String },
    /// The function at a slot another value found, in a class table another value found. Two
    /// classes whose first base is the same class keep that base's virtuals in the same slots.
    SlotIn { table: String, slot: String },
    /// The member an accessor another value found reads from `this` with its first instruction.
    FirstLoad { function: String },
    /// The size every direct caller of a constructor another value found allocates it with.
    AllocationSize { constructor: String },
    /// The member of `this` that a function another value found compares with the `gfx::Rect` its
    /// argument points at. See `Finder::rect_member`.
    RectMember { function: String },
    /// A function another value found, then the steps.
    From {
        function: String,
        #[serde(default)]
        steps: Vec<Step>,
    },
    /// A slot another value found, moved by the number of virtuals a public header declares
    /// between the two.
    SlotAdd { slot: String, add: i32 },
    /// The function at `slot` of every class table that holds `function` at slot `at`, all found
    /// by other values. Every such table must hold the same function there.
    SlotWith {
        function: String,
        at: String,
        slot: String,
    },
    /// The one function linked to others by its calls: a caller of `calls`, a direct callee of a
    /// function that uses one of `called_by_texts`, or both, narrowed by the options.
    Linked {
        #[serde(default)]
        calls: Option<String>,
        #[serde(default)]
        called_by_texts: Option<Vec<String>>,
        /// It calls or jumps to no function directly other than `calls`. Without `calls`, it calls
        /// or jumps to no function directly at all.
        #[serde(default)]
        only_call: bool,
        /// The table slots of its virtual calls, in order, are exactly these.
        #[serde(default)]
        virtual_slots: Option<Vec<u32>>,
        /// A function another value found calls or jumps to it directly.
        #[serde(default)]
        called_by: Option<String>,
    },
    /// The function that most code using one of the texts calls next, as the call that takes the
    /// text, when it is called after a use at least `lead` times as often as the next function.
    CalledWith { texts: Vec<String>, lead: u32 },
    /// The one function the class tables of a views class hold, by the class names
    /// `METADATA_HEADER` gives it, that calls or jumps to `calls`, which another value found. An
    /// override that calls the base's version first is found this way.
    ClassCalling {
        names: Vec<String>,
        #[serde(default)]
        part: Part,
        calls: String,
    },
    /// The constructor of a views class, by its class names. See `Finder::writers`.
    ClassConstructor {
        names: Vec<String>,
        #[serde(default)]
        part: Part,
    },
    /// The slot of the deleting destructor in the class tables of a views class, by its class
    /// names. See `Finder::writers`.
    ClassDestructorSlot {
        names: Vec<String>,
        #[serde(default)]
        part: Part,
    },
    /// The one member of `this` that a function another value found reads with a load of `width`
    /// bytes, as a `switch` on an enum member reads it. Copies of `this` into other registers are
    /// followed through the body, and a call ends `this` in the registers a call may change.
    ThisMember { function: String, width: i64 },
    /// The one function whose result decides whether the code reaches a use of one of the texts:
    /// a direct call, then straight code to a conditional jump that goes to, or falls through to,
    /// straight code that uses the text. A source `if (!result) return Error("text");` reads so.
    TestedBeforeText { texts: Vec<String> },
    /// The one function that a function using one of the texts calls directly and that other
    /// callers of `function`, which another value found, call next after their call to `function`,
    /// at least `callers_least` of them. Where public source shows more than one such caller, a
    /// function that only one caller happens to call next is left out.
    CalledNextAfter {
        function: String,
        called_by_texts: Vec<String>,
        #[serde(default = "one_caller")]
        callers_least: u32,
    },
    /// The value that other descriptions of the same fact give, each read from the build another
    /// way. Every one that is found must give the same value, and at least one must be found.
    Agreed { values: Vec<String> },
    /// The first class table the one function that uses one of the texts, and every text of
    /// `also`, loads after its first use of the texts: the table of the object the text names, as
    /// a views metadata macro builds a property object from its name and type.
    TableAfterText {
        texts: Vec<String>,
        #[serde(default)]
        also: Vec<String>,
    },
    /// The one table slot the virtual calls of a function another value found read, as a thunk
    /// for a pointer to a virtual member function reads it.
    VirtualSlot { function: String },
    /// Of the listed functions that use one of the texts, or with `named_static` the static that
    /// names one, the one the most words outside the code hold, when at least `lead` times as many
    /// hold it as the next. A virtual function of a base class that its many subclasses inherit is
    /// held by the class table of each of them. A use in code the exception table does not list
    /// is left out, as such code is no function a table can hold apart from its own start.
    MostHeld {
        texts: Vec<String>,
        #[serde(default)]
        named_static: Option<u32>,
        lead: u32,
    },
    /// Of the functions `up` levels of callers above a start, the one called from the most places,
    /// when it has at least `lead` times as many call sites as the next. The start is the functions
    /// that use one of the texts, or the one function another value found. Each level is every
    /// function that calls one of the level below. A function that many parts of the browser call
    /// sits above helpers that only it calls, so of the functions over them it is the one most code
    /// calls.
    MostCalledAbove {
        #[serde(default)]
        texts: Vec<String>,
        #[serde(default)]
        function: Option<String>,
        up: u32,
        lead: u32,
    },
    /// What `AutocompleteClassifier::Classify`, which another value found, builds, reads and calls
    /// around its one call to `AutocompleteController::Start`, `start`, which another value found.
    /// See `classify_reads`.
    ClassifyRead {
        function: String,
        start: String,
        read: ClassifyPart,
    },
    /// What the copy assignment of `AutocompleteMatch`, which another value found, assigns. See
    /// `match_assign_reads`.
    MatchAssignRead { function: String, read: MatchPart },
    /// Of the functions called from at least `call_sites_least` places that only fill the object
    /// they are given, in at most `at_most_bytes` bytes as `Finder::fills_this` reads it, the one
    /// that has more than half of its call sites in functions that also call `beside`, which
    /// another value found. A constructor that takes nothing is written all over the source, and
    /// most code that makes an object so destroys it in the same function, so most of its call
    /// sites lie beside a call to the destructor. No one function that calls it has to keep the
    /// call: an optimiser may inline the constructor into any of them.
    FillerBeside {
        beside: String,
        call_sites_least: u32,
        at_most_bytes: u32,
    },
}

/// A function is called next by one caller unless its description asks for more.
fn one_caller() -> u32 {
    1
}

/// What a `classify_read` description reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassifyPart {
    /// Where the classifier keeps its `AutocompleteController`.
    Controller,
    /// Where the classifier keeps its `AutocompleteSchemeClassifier`.
    SchemeClassifier,
    /// The `AutocompleteInput` constructor it calls.
    InputNew,
    /// The argument that constructor takes the page classification in, counting `this` as 0.
    InputPageArgument,
    /// The `AutocompleteInput` destructor.
    InputDrop,
    /// Where the input keeps `prevent_inline_autocomplete_`.
    PreventInline,
    /// Where the input keeps `omit_asynchronous_matches_`.
    OmitAsynchronous,
    /// Where the controller keeps `published_result_`.
    PublishedResult,
    /// The copy assignment of `AutocompleteMatch`.
    MatchAssign,
}

/// What a `match_assign_read` description reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchPart {
    /// Where a match keeps `destination_url`.
    Destination,
    /// Where a match keeps `contents`.
    Contents,
    /// Where a match keeps `description`.
    Description,
    /// The size of a match.
    Size,
}

/// Which table of a views object a class description means.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// The table at the object's start.
    #[default]
    Object,
    /// The table of the object's `views::View` part.
    View,
}

/// A step from one function to another. The steps that read a function's calls leave out its
/// calls to `__security_check_cookie`, which the compiler adds to every guarded stack frame,
/// except `callee_before`, which counts the calls as the code makes them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Up to this many times, the function that calls this one from its only call site, while
    /// nothing takes this one's address. An optimiser may move a body into a helper with one
    /// caller. Stopping early is not a failure.
    SoleCaller(u32),
    /// The only function that calls this one and is no larger than this many bytes.
    OnlyCallerAtMostBytes(u32),
    /// The function that calls this one and is itself called from the most places, when it has at
    /// least this many times as many call sites as the next one.
    MostCallersLead(u32),
    /// The function this one calls at this place, counting its direct calls from 0.
    CalleeNth(usize),
    /// The first function this one calls directly. Must be `true`.
    FirstCallee(bool),
    /// The last function this one calls directly. Must be `true`.
    LastCallee(bool),
    /// The function this one calls `back` calls before its first call to `function`, which
    /// another value found.
    CalleeBefore { function: String, back: usize },
    /// The function this one calls that is called from the most places, when it has at least
    /// `lead` times as many call sites as the next one. The functions `except` names, which
    /// other values found, are left out.
    MostCalledCallee {
        lead: u32,
        #[serde(default)]
        except: Vec<String>,
    },
    /// The one function this one calls directly right after it sets the first argument after
    /// `this`, `edx`, to this value with `mov edx, value`, with no other write to `edx` and no
    /// other call between. An enum argument written in the source is passed so.
    CalleeWithSecondArgument(u32),
    /// The first function this one calls or jumps to directly, `__security_check_cookie` left
    /// out. A wrapper that passes its arguments on reaches its target first. Must be `true`.
    FirstBranch(bool),
    /// Of the callers of this one, each taken up through its sole callers as `sole_caller` takes
    /// it, at most `sole` times, the one called from the most places, when it has at least `lead`
    /// times as many call sites as the next one. A small getter an optimiser inlined into one
    /// large caller still has its own copy, which only the function above it calls.
    MostCallersLeadAbove { lead: u32, sole: u32 },
    /// A check that moves nowhere: this function is called or jumped to directly from at least
    /// this many places. A function all of Chromium uses is not one that a single file calls.
    CallSitesLeast(u32),
    /// A check that moves nowhere: this function is no larger than this many bytes. A function
    /// the exception table does not list is measured as `Finder::extent` reads it.
    AtMostBytes(u32),
    /// A check that moves nowhere: this function calls itself directly, as the destructor of a
    /// class that owns another object of its own class does. Must be `true`.
    CallsItself(bool),
    /// A check that moves nowhere: this function calls or jumps directly to the one another
    /// value found, as the destructor of a class reaches the destructor of a member.
    Calls(String),
    /// A check that moves nowhere: this function only fills the object it is given and returns
    /// it, in at most this many bytes. See `Finder::fills_this`.
    FillsThisAtMostBytes(u32),
}

impl Step {
    /// The values this step is found from.
    fn needs(&self) -> Vec<&str> {
        match self {
            Step::CalleeBefore { function, .. } | Step::Calls(function) => vec![function],
            Step::MostCalledCallee { except, .. } => except.iter().map(String::as_str).collect(),
            _ => vec![],
        }
    }
}

impl How {
    /// The values this one is found from.
    pub fn needs(&self) -> Vec<&str> {
        match self {
            How::Class { .. }
            | How::CalledWith { .. }
            | How::ClassConstructor { .. }
            | How::ClassDestructorSlot { .. }
            | How::TestedBeforeText { .. }
            | How::TableAfterText { .. }
            | How::MostHeld { .. } => vec![],
            How::ClassCalling { calls, .. } => vec![calls],
            How::ThisMember { function, .. }
            | How::CalledNextAfter { function, .. }
            | How::VirtualSlot { function }
            | How::SlotHeld { function } => vec![function],
            How::Trace { steps, .. } => steps.iter().flat_map(Step::needs).collect(),
            How::TableOf { function, .. } => vec![function],
            How::TableSlot { table, .. } => vec![table],
            How::SlotOf { table, function } => vec![table, function],
            How::SlotIn { table, slot } => vec![table, slot],
            How::FirstLoad { function } => vec![function],
            How::RectMember { function } => vec![function],
            How::AllocationSize { constructor } => vec![constructor],
            How::From { function, steps } => std::iter::once(function.as_str())
                .chain(steps.iter().flat_map(Step::needs))
                .collect(),
            How::SlotAdd { slot, .. } => vec![slot],
            How::SlotWith { function, at, slot } => vec![function, at, slot],
            How::Linked {
                calls, called_by, ..
            } => calls.iter().chain(called_by).map(String::as_str).collect(),
            How::MostCalledAbove { function, .. } => function.iter().map(String::as_str).collect(),
            How::ClassifyRead {
                function, start, ..
            } => vec![function, start],
            How::MatchAssignRead { function, .. } => vec![function],
            How::FillerBeside { beside, .. } => vec![beside],
            How::Agreed { values } => values.iter().map(String::as_str).collect(),
        }
    }
}

/// Reads a description file and checks that every value is described once, from a named source.
pub fn parse(text: &str) -> Result<Vec<Description>, String> {
    let file: Descriptions = serde_json::from_str(text)
        .map_err(|error| format!("the descriptions are not valid: {error}"))?;
    if file.schema != SCHEMA {
        return Err(format!(
            "the descriptions are schema {}, and this finder reads {SCHEMA}",
            file.schema
        ));
    }
    let mut paths = HashSet::new();
    for description in &file.values {
        if !paths.insert(description.path.as_str()) {
            return Err(format!("{} is described twice", description.path));
        }
        if description.source.is_empty() || description.tag.is_empty() {
            return Err(format!(
                "{} names no public source file and tag",
                description.path
            ));
        }
        let empty = match &description.how {
            How::Class { names, .. }
            | How::ClassCalling { names, .. }
            | How::ClassConstructor { names, .. }
            | How::ClassDestructorSlot { names, .. } => names.is_empty(),
            How::Trace { texts, .. }
            | How::CalledWith { texts, .. }
            | How::TestedBeforeText { texts }
            | How::TableAfterText { texts, .. } => texts.is_empty(),
            How::MostHeld { texts, lead, .. } => texts.is_empty() || *lead == 0,
            How::MostCalledAbove {
                texts,
                function,
                lead,
                ..
            } => (texts.is_empty() && function.is_none()) || *lead == 0,
            How::CalledNextAfter {
                called_by_texts,
                callers_least,
                ..
            } => called_by_texts.is_empty() || *callers_least == 0,
            How::Agreed { values } => values.is_empty(),
            How::FillerBeside {
                call_sites_least,
                at_most_bytes,
                ..
            } => *call_sites_least == 0 || *at_most_bytes == 0,
            How::ThisMember { width, .. } => !matches!(*width, 1 | 2 | 4 | 8),
            How::Linked {
                calls,
                called_by_texts,
                ..
            } => {
                called_by_texts.as_ref().is_some_and(Vec::is_empty)
                    || (calls.is_none() && called_by_texts.is_none())
            }
            _ => false,
        };
        if empty {
            return Err(format!("{} has nothing to look for", description.path));
        }
        if let How::MostCalledAbove {
            texts,
            function: Some(_),
            ..
        } = &description.how
        {
            if !texts.is_empty() {
                return Err(format!(
                    "{} starts from both texts and a function",
                    description.path
                ));
            }
        }
        let steps: &[Step] = match &description.how {
            How::Trace { steps, .. } | How::From { steps, .. } => steps.as_slice(),
            _ => &[],
        };
        if steps.iter().any(|step| {
            matches!(
                step,
                Step::FirstCallee(false)
                    | Step::LastCallee(false)
                    | Step::FirstBranch(false)
                    | Step::CallsItself(false)
            )
        }) {
            return Err(format!("{} has a step set to false", description.path));
        }
        if steps.iter().any(|step| {
            matches!(
                step,
                Step::CallSitesLeast(0) | Step::AtMostBytes(0) | Step::FillsThisAtMostBytes(0)
            )
        }) {
            return Err(format!(
                "{} has a check that asks nothing",
                description.path
            ));
        }
    }
    // A value may need one that has no description yet. It is then reported as not found, with
    // the value it waits for, so the description is ready when its input gets one.
    Ok(file.values)
}

/// The checked-in descriptions.
pub fn descriptions() -> Result<Vec<Description>, String> {
    parse(DESCRIPTIONS)
}

/// What the finder made of one build.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    /// Each value found, by path.
    pub values: BTreeMap<String, u64>,
    /// Each value not found, by path, with the reason.
    pub not_found: BTreeMap<String, String>,
}

impl Found {
    /// The row values only: the steps whose path starts with `_` are left out.
    pub fn row_values(&self) -> impl Iterator<Item = (&String, &u64)> {
        self.values
            .iter()
            .filter(|(path, _)| !path.starts_with('_'))
    }

    /// The build part of the row the values found would make, so a rule that reads other values
    /// of a row can read them.
    pub fn as_row(&self) -> Value {
        let mut row = Value::Object(serde_json::Map::new());
        for (path, value) in self.row_values() {
            if path.starts_with("frame.") || path.contains('[') {
                continue;
            }
            let keys: Vec<&str> = path.split('.').collect();
            put(&mut row, &keys, Value::String(format!("{value:#x}")));
        }
        row
    }
}

/// Puts `value` at the path `keys` of a row object, making the objects on the way.
fn put(row: &mut Value, keys: &[&str], value: Value) {
    let Some(object) = row.as_object_mut() else {
        return;
    };
    match keys {
        [] => {}
        [last] => {
            object.insert((*last).to_owned(), value);
        }
        [first, rest @ ..] => {
            let next = object
                .entry(*first)
                .or_insert_with(|| Value::Object(serde_json::Map::new()));
            put(next, rest, value);
        }
    }
}

/// The rows of the table checked in with the runtime. Each is a verified row.
pub fn checked_in_rows() -> Vec<Value> {
    serde_json::from_str::<Value>(crate::hold::CHECKED_IN_TABLE)
        .ok()
        .and_then(|table| table["rows"].as_array().cloned())
        .unwrap_or_default()
}

/// Adds every value the verified `rows` record that the finder neither found nor has a
/// description for, as not found for want of one, so a report names every value a new row still
/// needs. A value that is no fact of the binary, that a row records as nothing, or that the found
/// values make unused is not needed. An item of a list is named by its list.
pub fn with_undescribed(mut found: Found, rows: &[Value]) -> Found {
    let row = found.as_row();
    for verified in rows {
        for (path, value) in verified_values(verified) {
            if value == 0 || value == ABSENT || crate::row_features::unused(&row, &path).is_some() {
                continue;
            }
            let field = crate::row_features::field_of(&path);
            if !names(&found.values, field) && !names(&found.not_found, field) {
                found
                    .not_found
                    .insert(field.to_owned(), "no description".to_owned());
            }
        }
    }
    found
}

/// Whether `map` holds the field, or an item of it when it is a list.
fn names<T>(map: &BTreeMap<String, T>, field: &str) -> bool {
    let item = format!("{field}[");
    map.contains_key(field) || map.keys().any(|key| key.starts_with(&item))
}

/// Applies every description to one build.
pub fn find(pe: &PeFile, descriptions: &[Description]) -> Found {
    let mut finder = Finder {
        pe,
        ranges: pe.function_ranges(),
        by_path: descriptions
            .iter()
            .map(|description| (description.path.as_str(), description))
            .collect(),
        done: BTreeMap::new(),
        busy: BTreeSet::new(),
        cookie: pe.security_cookie(),
    };
    for description in descriptions {
        let _ = finder.value(&description.path);
    }
    let mut found = Found::default();
    for (path, result) in finder.done {
        match result {
            Ok(value) => {
                found.values.insert(path, value);
            }
            Err(reason) => {
                found.not_found.insert(path, reason);
            }
        }
    }
    found
}

/// The one item of a set, or why there is not one.
fn one<T: Copy + std::fmt::LowerHex>(items: &BTreeSet<T>, what: &str) -> Result<T, String> {
    let mut iter = items.iter();
    match (iter.next(), iter.next()) {
        (Some(only), None) => Ok(*only),
        (None, _) => Err(format!("no {what}")),
        _ => Err(format!(
            "{} {what}: {}",
            items.len(),
            items
                .iter()
                .take(8)
                .map(|item| format!("{item:#x}"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

struct Finder<'d, 'p, 'a> {
    pe: &'p PeFile<'a>,
    ranges: BTreeMap<u32, u32>,
    by_path: BTreeMap<&'d str, &'d Description>,
    done: BTreeMap<String, Result<u64, String>>,
    busy: BTreeSet<String>,
    /// Where the module keeps its stack cookie, which names `__security_check_cookie`.
    cookie: Option<u32>,
}

/// One instruction of a function body, at `at`.
struct Op<'a> {
    at: u32,
    bytes: &'a [u8],
    instruction: x64::Instruction,
}

impl Op<'_> {
    /// The REX byte, the opcode and where the opcode is, for an instruction of the one-byte map.
    fn one_byte(&self) -> Option<(u8, u8, usize)> {
        let mut at = 0;
        while matches!(
            *self.bytes.get(at)?,
            0x66 | 0x67 | 0xF2 | 0xF3 | 0x2E | 0x3E | 0x26 | 0x36 | 0x64 | 0x65 | 0xF0
        ) {
            at += 1;
        }
        let mut rex = 0;
        if *self.bytes.get(at)? & 0xF0 == 0x40 {
            rex = self.bytes[at];
            at += 1;
        }
        let opcode = *self.bytes.get(at)?;
        match opcode {
            0x0F | 0x62 | 0xC4 | 0xC5 => None,
            _ => Some((rex, opcode, at)),
        }
    }

    /// The displacement from a register, as in `[rcx + 0x18]`.
    fn displacement(&self) -> Option<i64> {
        let (at, size) = self.instruction.displacement?;
        let raw = self.bytes.get(at..at + size)?;
        match size {
            1 => Some(i64::from(raw[0] as i8)),
            4 => Some(i64::from(i32::from_le_bytes(raw.try_into().ok()?))),
            _ => None,
        }
    }

    /// The target of a direct `call`, or with `jumps` of a direct `jmp` too.
    fn branch(&self, jumps: bool) -> Option<u32> {
        let opcode = *self.bytes.first()?;
        if self.bytes.len() != 5 || !(opcode == 0xE8 || (jumps && opcode == 0xE9)) {
            return None;
        }
        let relative = i32::from_le_bytes(self.bytes[1..5].try_into().ok()?);
        u32::try_from(i64::from(self.at) + 5 + i64::from(relative)).ok()
    }

    /// Whether the instruction covers the address `rva`.
    fn holds(&self, rva: u32) -> bool {
        (self.at..self.at + self.bytes.len() as u32).contains(&rva)
    }

    /// The target of a direct jump: `jmp rel32`, `jmp rel8` or a conditional jump.
    fn jump(&self) -> Option<u32> {
        if self.bytes.first() == Some(&0xE9) {
            return self.branch(true);
        }
        if let [0xEB, relative] = *self.bytes {
            return u32::try_from(i64::from(self.at) + 2 + i64::from(relative as i8)).ok();
        }
        self.conditional()
    }

    /// The target of a conditional jump, `jcc rel8` or `jcc rel32`.
    fn conditional(&self) -> Option<u32> {
        let mut at = 0;
        while matches!(*self.bytes.get(at)?, 0x2E | 0x3E) {
            at += 1;
        }
        let (size, from) = match *self.bytes.get(at)? {
            0x70..=0x7F => (1, at + 1),
            0x0F if matches!(*self.bytes.get(at + 1)?, 0x80..=0x8F) => (4, at + 2),
            _ => return None,
        };
        if from + size != self.bytes.len() {
            return None;
        }
        let raw = &self.bytes[from..];
        let relative = match size {
            1 => i64::from(raw[0] as i8),
            _ => i64::from(i32::from_le_bytes(raw.try_into().ok()?)),
        };
        u32::try_from(i64::from(self.at) + self.bytes.len() as i64 + relative).ok()
    }

    /// How the instruction moves on: to a direct call, out of the straight code by a jump, a
    /// return or an indirect call, by a conditional jump, or to the next instruction.
    fn flow(&self) -> Flow {
        if let Some(target) = self.branch(false) {
            return Flow::Call(target);
        }
        if let Some(target) = self.conditional() {
            return Flow::Conditional(target);
        }
        let leaves = match self.one_byte() {
            Some((_, 0xC2 | 0xC3 | 0xE8 | 0xE9 | 0xEB, _)) => true,
            Some((_, 0xFF, at)) => self
                .bytes
                .get(at + 1)
                .is_some_and(|modrm| (2..=5).contains(&((modrm >> 3) & 7))),
            _ => false,
        };
        match leaves {
            true => Flow::Leaves,
            false => Flow::Straight,
        }
    }

    /// The value of `mov edx, imm32`, which sets the first argument after `this`.
    fn sets_second_argument(&self) -> Option<u32> {
        match *self.bytes {
            [0xBA, a, b, c, d] => Some(u32::from_le_bytes([a, b, c, d])),
            _ => None,
        }
    }

    /// The class table a `lea r64, [rip + table]` loads, when the word there points at code.
    fn loads_table(&self, pe: &PeFile) -> Option<u32> {
        let [rex, 0x8D, modrm, a, b, c, d] = *self.bytes else {
            return None;
        };
        if rex & 0xF8 != 0x48 || modrm & 0xC7 != 0x05 {
            return None;
        }
        let target = i64::from(self.at) + 7 + i64::from(i32::from_le_bytes([a, b, c, d]));
        let target = u32::try_from(target).ok()?;
        pe.pointer_rva(target)
            .is_some_and(|entry| pe.is_code(entry))
            .then_some(target)
    }
}

/// How an instruction moves on, as `Op::flow` reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Straight,
    Call(u32),
    Conditional(u32),
    Leaves,
}

/// The registers a call may change under the Windows x64 convention: rax, rcx, rdx, r8 to r11.
const CALL_CHANGES: [u8; 7] = [0, 1, 2, 8, 9, 10, 11];

/// The candidate counted the most times, when it is counted at least `lead` times as often as
/// the next one. Otherwise the two highest counts, or nothing when there are no candidates.
fn leader(mut counted: Vec<(usize, u32)>, lead: u32) -> Result<u32, Option<(usize, usize)>> {
    counted.sort_unstable_by(|a, b| b.cmp(a));
    match counted.as_slice() {
        [] => Err(None),
        [(_, only)] => Ok(*only),
        [(first, top), (second, _), ..] => match *first >= (lead as usize) * (*second).max(1) {
            true => Ok(*top),
            false => Err(Some((*first, *second))),
        },
    }
}

/// The register `this` comes in, `rcx`, by its number in an instruction.
const THIS_REGISTER: u8 = 1;
/// The register the first argument after `this` comes in, `rdx`.
const ARGUMENT_REGISTER: u8 = 2;
/// The size of a `gfx::Rect`: an origin of two ints, then a size of two ints.
const RECT_BYTES: i64 = 16;

/// What the rect reader needs of a VEX prefix: its register extensions and `pp`, the legacy
/// prefix it stands for.
#[derive(Debug, Clone, Copy)]
struct Vex {
    r: bool,
    x: bool,
    b: bool,
    pp: u8,
}

/// The ModRM operand of an instruction. `base` is the register a memory operand is addressed
/// from, or the register itself in mode 3, and `None` for an address relative to `rip` or one with
/// an index register.
#[derive(Debug, Clone, Copy)]
struct Operand {
    mode: u8,
    reg: u8,
    base: Option<u8>,
    displacement: i64,
}

/// An instruction as the rect reader reads it: its prefixes, opcode map and opcode, and where its
/// ModRM byte is when the opcode is one the reader follows.
#[derive(Debug, Clone, Copy)]
struct Coded {
    /// The `0x66` prefix.
    operand_16: bool,
    /// The `0xF3` prefix.
    repeat: bool,
    /// The `0xF2` prefix.
    repeat_not: bool,
    rex: u8,
    /// 0 for the one byte opcodes, 1 for `0F`, 2 for `0F 38` and 3 for `0F 3A`.
    map: u8,
    opcode: u8,
    vex: Option<Vex>,
    modrm: Option<usize>,
}

impl Coded {
    fn read(bytes: &[u8]) -> Option<Coded> {
        let mut code = Coded {
            operand_16: false,
            repeat: false,
            repeat_not: false,
            rex: 0,
            map: 0,
            opcode: 0,
            vex: None,
            modrm: None,
        };
        let mut at = 0;
        loop {
            match *bytes.get(at)? {
                0x66 => code.operand_16 = true,
                0xF3 => code.repeat = true,
                0xF2 => code.repeat_not = true,
                0xF0 | 0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 | 0x67 => {}
                _ => break,
            }
            at += 1;
        }
        if bytes.get(at)? & 0xF0 == 0x40 {
            code.rex = bytes[at];
            at += 1;
        }
        code.opcode = *bytes.get(at)?;
        match code.opcode {
            0x0F => {
                code.map = 1;
                code.opcode = *bytes.get(at + 1)?;
                if matches!(
                    code.opcode,
                    0x10 | 0x12 | 0x16 | 0x28 | 0x40
                        ..=0x4F | 0x50 | 0x6F | 0x7E | 0xAF | 0xB6 | 0xB7 | 0xBE | 0xBF | 0xD7
                ) {
                    code.modrm = Some(at + 2);
                }
            }
            0xC5 => {
                let payload = *bytes.get(at + 1)?;
                code.map = 1;
                code.opcode = *bytes.get(at + 2)?;
                code.vex = Some(Vex {
                    r: payload & 0x80 == 0,
                    x: false,
                    b: false,
                    pp: payload & 3,
                });
                code.modrm = Some(at + 3);
            }
            0xC4 => {
                let (first, second) = (*bytes.get(at + 1)?, *bytes.get(at + 2)?);
                code.map = first & 0x1F;
                code.opcode = *bytes.get(at + 3)?;
                code.vex = Some(Vex {
                    r: first & 0x80 == 0,
                    x: first & 0x40 == 0,
                    b: first & 0x20 == 0,
                    pp: second & 3,
                });
                code.modrm = Some(at + 4);
            }
            0x00..=0x03
            | 0x08..=0x0B
            | 0x10..=0x13
            | 0x18..=0x1B
            | 0x20..=0x23
            | 0x28..=0x2B
            | 0x30..=0x33
            | 0x38..=0x3B
            | 0x63
            | 0x80..=0x8B
            | 0x8D
            | 0xC0
            | 0xC1
            | 0xC6
            | 0xC7
            | 0xD0..=0xD3
            | 0xF6
            | 0xF7
            | 0xFE
            | 0xFF => code.modrm = Some(at + 1),
            _ => {}
        }
        Some(code)
    }

    fn operand(&self, bytes: &[u8]) -> Option<Operand> {
        let at = self.modrm?;
        let modrm = *bytes.get(at)?;
        let (mode, reg, rm) = (modrm >> 6, (modrm >> 3) & 7, modrm & 7);
        let (r, x, b) = match self.vex {
            Some(vex) => (vex.r, vex.x, vex.b),
            None => (self.rex & 4 != 0, self.rex & 2 != 0, self.rex & 1 != 0),
        };
        let reg = reg | (u8::from(r) << 3);
        let high = u8::from(b) << 3;
        if mode == 3 {
            return Some(Operand {
                mode,
                reg,
                base: Some(rm | high),
                displacement: 0,
            });
        }
        let mut next = at + 1;
        let base = if rm == 4 {
            let sib = *bytes.get(next)?;
            next += 1;
            let indexed = (sib >> 3) & 7 != 4 || x;
            (!indexed && !(mode == 0 && sib & 7 == 5)).then_some((sib & 7) | high)
        } else {
            (!(mode == 0 && rm == 5)).then_some(rm | high)
        };
        let displacement = match mode {
            1 => i64::from(*bytes.get(next)? as i8),
            2 => i64::from(i32::from_le_bytes(
                bytes.get(next..next + 4)?.try_into().ok()?,
            )),
            _ => 0,
        };
        Some(Operand {
            mode,
            reg,
            base,
            displacement,
        })
    }

    /// How many bytes the instruction loads from its memory operand, for the loads a comparison of
    /// two rects is made of, or `None` for any other instruction.
    fn load_width(&self) -> Option<i64> {
        let scalar = if self.rex & 8 != 0 {
            8
        } else if self.operand_16 {
            2
        } else {
            4
        };
        match (self.vex, self.map, self.opcode) {
            (Some(vex), 1, 0x10) => Some(match vex.pp {
                2 => 4,
                3 => 8,
                _ => 16,
            }),
            (Some(_), 1, 0x28) => Some(16),
            (Some(vex), 1, 0x6F) if matches!(vex.pp, 1 | 2) => Some(16),
            (Some(vex), 1, 0x7E) if vex.pp == 2 => Some(8),
            (Some(_), ..) => None,
            (None, 0, 0x03 | 0x2B | 0x33 | 0x39 | 0x3B | 0x8B) => Some(scalar),
            (None, 1, 0x10) if self.repeat => Some(4),
            (None, 1, 0x10) if self.repeat_not => Some(8),
            (None, 1, 0x10 | 0x28) => Some(16),
            (None, 1, 0x6F) if self.operand_16 || self.repeat => Some(16),
            (None, 1, 0x6F | 0x12 | 0x16) => Some(8),
            (None, 1, 0x7E) if self.repeat => Some(8),
            _ => None,
        }
    }

    /// The general registers the instruction writes, as far as the rect reader must know: a
    /// register that held `this` or the argument holds it no longer once written.
    fn written(&self, operand: Option<Operand>) -> [Option<u8>; 2] {
        let reg = operand.map(|operand| operand.reg);
        let register = operand
            .filter(|operand| operand.mode == 3)
            .and_then(|operand| operand.base);
        let extension = reg.map(|reg| reg & 7);
        let one = |written: Option<u8>| [written, None];
        if let Some(vex) = self.vex {
            return match (self.map, self.opcode) {
                (1, 0x50 | 0xD7) => one(reg),
                (1, 0x7E) if vex.pp == 1 => one(register),
                _ => [None, None],
            };
        }
        let low = (self.opcode & 7) | ((self.rex & 1) << 3);
        match (self.map, self.opcode) {
            (0, 0x58..=0x5F | 0xB8..=0xBF) => one(Some(low)),
            (0, 0x86 | 0x87) => [reg, register],
            (
                0,
                0x02 | 0x03 | 0x0A | 0x0B | 0x12 | 0x13 | 0x1A | 0x1B | 0x22 | 0x23 | 0x2A | 0x2B
                | 0x32 | 0x33 | 0x63 | 0x8A | 0x8B | 0x8D,
            ) => one(reg),
            (
                0,
                0x00
                | 0x01
                | 0x08
                | 0x09
                | 0x10
                | 0x11
                | 0x18
                | 0x19
                | 0x20
                | 0x21
                | 0x28
                | 0x29
                | 0x30
                | 0x31
                | 0x88
                | 0x89
                | 0xC0
                | 0xC1
                | 0xC6
                | 0xC7
                | 0xD0..=0xD3,
            ) => one(register),
            (0, 0x80..=0x83) if extension != Some(7) => one(register),
            (0, 0xF6 | 0xF7 | 0xFE | 0xFF) if extension.is_some_and(|extension| extension <= 3) => {
                one(register)
            }
            (1, 0x40..=0x4F | 0x50 | 0xAF | 0xB6 | 0xB7 | 0xBE | 0xBF | 0xD7) => one(reg),
            (1, 0x7E) if self.operand_16 => one(register),
            _ => [None, None],
        }
    }

    /// The registers a 64-bit `mov` from one register to another copies from and to.
    fn copied(&self, operand: Option<Operand>) -> Option<(u8, u8)> {
        let operand = operand.filter(|operand| operand.mode == 3)?;
        let base = operand.base?;
        if self.vex.is_some() || self.map != 0 || self.rex & 8 == 0 {
            return None;
        }
        match self.opcode {
            0x89 => Some((operand.reg, base)),
            0x8B => Some((base, operand.reg)),
            _ => None,
        }
    }

    /// Whether the instruction is a call, direct or through memory or a register.
    fn calls(&self, operand: Option<Operand>) -> bool {
        if self.vex.is_some() || self.map != 0 {
            return false;
        }
        match self.opcode {
            0xE8 => true,
            0xFF => operand.is_some_and(|operand| matches!(operand.reg & 7, 2 | 3)),
            _ => false,
        }
    }

    /// Whether the instruction leaves the straight code: a call, a jump or a return.
    fn leaves(&self, operand: Option<Operand>) -> bool {
        if self.vex.is_some() || self.map != 0 {
            return false;
        }
        match self.opcode {
            0xC2 | 0xC3 | 0xE8 | 0xE9 | 0xEB => true,
            0xFF => operand.is_some_and(|operand| (2..=5).contains(&(operand.reg & 7))),
            _ => false,
        }
    }
}

/// Whether the loads, each `(displacement, width)`, read every byte of a rect from `from` on.
fn covers(loads: &[(i64, i64)], from: i64) -> bool {
    (from..from + RECT_BYTES).all(|byte| {
        loads
            .iter()
            .any(|&(at, width)| (at..at + width).contains(&byte))
    })
}

/// The stack pointer, by its number in an instruction.
const STACK_REGISTER: u8 = 4;
/// The argument `AutocompleteClassifier::Classify` takes its `AutocompleteMatch*` in, counting
/// `this` as 0: `Classify(text, in_keyword_mode, allow_exact_keyword_match, page_classification,
/// match, alternate_nav_url)`.
const CLASSIFY_MATCH_ARGUMENT: i64 = 5;
/// How far apart `AutocompleteMatch` keeps `contents`, `contents_class`, `description`,
/// `description_class`, `description_for_shortcuts` and `description_class_for_shortcuts`: each
/// string and each list of classifications is three words.
const MATCH_TEXT_STEP: i64 = 0x18;

/// What a register holds, as the autocomplete readers follow it through a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// `this`, as it came in `rcx`.
    This,
    /// The address `rsp + offset` after the prologue: an object on the stack.
    Stack(i64),
    /// A number.
    Number(i64),
    /// An argument the caller passed on its stack, counting `this` as 0.
    Argument(i64),
    /// The member of `this` at the offset, loaded whole.
    Member(i64),
    /// The address of the member of `this` at the offset.
    MemberOf(i64),
}

/// What an autocomplete reader sees a body do, in the order of its code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// A direct call, with what `rcx`, `rdx` and `r8` held.
    Call {
        target: u32,
        rcx: Option<Held>,
        rdx: Option<Held>,
        r8: Option<Held>,
    },
    /// A one-byte store of `value` into memory addressed from `base` plus `displacement`.
    StoreByte {
        base: Option<Held>,
        displacement: i64,
        value: Option<Held>,
    },
    /// A load of eight bytes of the member of `this` at the offset.
    LoadThis(i64),
    /// A memory operand addressed from a register that holds the member of `this` at `member`.
    /// `multiplied` is the factor when the instruction is `imul reg, [memory], factor`.
    FromMember {
        member: i64,
        displacement: i64,
        multiplied: Option<i64>,
    },
    /// `add reg, [this + member]` while `reg` held the number.
    AddedTo { member: i64, number: i64 },
    /// `imul reg, [memory], factor`.
    Multiplied(i64),
    /// A displacement from a register in a memory operand, or the offset of a member of `this`
    /// whose address a register takes.
    Offset(i64),
}

/// The opcode of an instruction of the one-byte map and where it is, after its legacy prefixes
/// and REX byte, with that REX byte.
fn opcode_of(bytes: &[u8]) -> Option<(u8, u8, usize)> {
    let mut at = 0;
    while matches!(
        *bytes.get(at)?,
        0x66 | 0xF3 | 0xF2 | 0xF0 | 0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 | 0x67
    ) {
        at += 1;
    }
    let mut rex = 0;
    if bytes.get(at)? & 0xF0 == 0x40 {
        rex = bytes[at];
        at += 1;
    }
    Some((rex, *bytes.get(at)?, at))
}

/// The immediate value of an instruction, read as a signed number of its size.
fn immediate_of(bytes: &[u8]) -> Option<i64> {
    let (at, size) = x64::decode_body(bytes)?.immediate?;
    let raw = bytes.get(at..at + size)?;
    Some(match size {
        1 => i64::from(raw[0] as i8),
        2 => i64::from(i16::from_le_bytes(raw.try_into().ok()?)),
        4 => i64::from(i32::from_le_bytes(raw.try_into().ok()?)),
        8 => i64::from_le_bytes(raw.try_into().ok()?),
        _ => return None,
    })
}

/// How many bytes the prologue moves `rsp` by: its pushes, then `sub rsp, size`. `None` when the
/// body starts some other way.
fn frame_bytes(ops: &[(u32, Vec<u8>)]) -> Option<i64> {
    let mut pushes = 0;
    for (_, bytes) in ops.iter().take(16) {
        match bytes.as_slice() {
            [0x50..=0x57] | [0x41, 0x50..=0x57] => pushes += 1,
            [0x48, 0x81, 0xEC, ..] | [0x48, 0x83, 0xEC, _] => {
                return Some(pushes * 8 + immediate_of(bytes)?);
            }
            _ => return None,
        }
    }
    None
}

/// What a body does that the autocomplete readers look at, following the registers that hold
/// `this`, objects on the stack, numbers, the caller's stack arguments and members of `this`. A
/// call ends every register a call may change, and leaves `rax` unknown. A `pop` changes nothing:
/// pops come before a return, and the code after a return goes on from a jump made earlier.
fn seen_in(ops: &[(u32, Vec<u8>)]) -> Vec<Seen> {
    let frame = frame_bytes(ops);
    let mut held: BTreeMap<u8, Held> = BTreeMap::from([(THIS_REGISTER, Held::This)]);
    let mut seen = Vec::new();
    for (at, bytes) in ops {
        let Some((rex, opcode, opcode_at)) = opcode_of(bytes) else {
            continue;
        };
        let wide = rex & 8 != 0;
        let low = (opcode & 7) | ((rex & 1) << 3);
        if opcode == 0xE8 && bytes.len() == 5 && opcode_at == 0 {
            let relative = i32::from_le_bytes(bytes[1..5].try_into().expect("four bytes"));
            if let Ok(target) = u32::try_from(i64::from(*at) + 5 + i64::from(relative)) {
                seen.push(Seen::Call {
                    target,
                    rcx: held.get(&THIS_REGISTER).copied(),
                    rdx: held.get(&ARGUMENT_REGISTER).copied(),
                    r8: held.get(&8).copied(),
                });
            }
            held.retain(|register, _| !CALL_CHANGES.contains(register));
            continue;
        }
        match opcode {
            // `pop`, which only an epilogue has.
            0x58..=0x5F => continue,
            // `mov r8, imm8`. Without a REX byte, 4 to 7 are the high bytes of the first four.
            0xB0..=0xB7 => {
                match (rex != 0 || opcode < 0xB4, immediate_of(bytes)) {
                    (true, Some(value)) => held.insert(low, Held::Number(value & 0xFF)),
                    _ => held.remove(&(opcode & 3)),
                };
                continue;
            }
            // `mov r32, imm32`, which clears the upper half, or `mov r64, imm64`.
            0xB8..=0xBF => {
                match immediate_of(bytes) {
                    Some(value) if wide => held.insert(low, Held::Number(value)),
                    Some(value) => held.insert(low, Held::Number(value & 0xFFFF_FFFF)),
                    None => held.remove(&low),
                };
                continue;
            }
            _ => {}
        }
        let Some(mut code) = Coded::read(bytes) else {
            continue;
        };
        if code.map == 0 && code.vex.is_none() && matches!(opcode, 0x69 | 0x6B) {
            code.modrm = Some(opcode_at + 1);
        }
        let operand = code.operand(bytes);
        if code.calls(operand) {
            held.retain(|register, _| !CALL_CHANGES.contains(register));
            continue;
        }
        let Some(operand) = operand else {
            continue;
        };
        let memory = operand.mode != 3;
        let base = match (memory, operand.base) {
            (true, Some(STACK_REGISTER)) => Some(Held::Stack(0)),
            (true, Some(register)) => held.get(&register).copied(),
            _ => None,
        };
        let displacement = operand.displacement;
        if memory && operand.base.is_some() {
            seen.push(Seen::Offset(displacement));
        }
        if let Some(Held::Member(member)) = base {
            let multiplied = match opcode {
                0x69 | 0x6B if code.map == 0 => immediate_of(bytes),
                _ => None,
            };
            seen.push(Seen::FromMember {
                member,
                displacement,
                multiplied,
            });
        }
        let source = held.get(&operand.reg).copied();
        let written: Option<(u8, Option<Held>)> = match (code.map, opcode, memory) {
            (0, 0x88, true) => {
                // Without a REX byte, 4 to 7 are the high bytes of the first four registers.
                let value = (rex != 0 || operand.reg < 4).then_some(source).flatten();
                seen.push(Seen::StoreByte {
                    base,
                    displacement,
                    value,
                });
                None
            }
            (0, 0xC6, true) => {
                let value = immediate_of(bytes).map(|value| Held::Number(value & 0xFF));
                seen.push(Seen::StoreByte {
                    base,
                    displacement,
                    value,
                });
                None
            }
            // `mov` from one register to another: a 32-bit one keeps only a number.
            (0, 0x89 | 0x8B, false) => {
                let (from, to) = match opcode {
                    0x89 => (operand.reg, operand.base),
                    _ => (operand.base.unwrap_or(0), Some(operand.reg)),
                };
                let value = held.get(&from).copied();
                let value = match wide {
                    true => value,
                    false => value.filter(|value| matches!(value, Held::Number(_))),
                };
                to.map(|to| (to, value))
            }
            (0, 0x8B, true) => {
                let value = match base {
                    Some(Held::This) if wide => {
                        seen.push(Seen::LoadThis(displacement));
                        Some(Held::Member(displacement))
                    }
                    Some(Held::Stack(0)) if wide => frame
                        .map(|frame| displacement - frame - 8)
                        .filter(|from| *from >= 0 && from % 8 == 0)
                        .map(|from| Held::Argument(from / 8)),
                    _ => None,
                };
                Some((operand.reg, value))
            }
            (0, 0x8D, true) => {
                let value = match base {
                    Some(Held::Stack(offset)) => Some(Held::Stack(offset + displacement)),
                    Some(Held::This) => {
                        seen.push(Seen::Offset(displacement));
                        Some(Held::MemberOf(displacement))
                    }
                    _ => None,
                };
                Some((operand.reg, value))
            }
            (0, 0x03, true) if wide => {
                if let (Some(Held::This), Some(Held::Number(number))) = (base, source) {
                    seen.push(Seen::AddedTo {
                        member: displacement,
                        number,
                    });
                }
                Some((operand.reg, None))
            }
            // `add` of two registers: `this` and a number make the address of a member.
            (0, 0x01 | 0x03, false) if wide => {
                let (to, from) = match opcode {
                    0x01 => (operand.base.unwrap_or(0), operand.reg),
                    _ => (operand.reg, operand.base.unwrap_or(0)),
                };
                let value = match (held.get(&to).copied(), held.get(&from).copied()) {
                    (Some(Held::This), Some(Held::Number(number)))
                    | (Some(Held::Number(number)), Some(Held::This)) => {
                        seen.push(Seen::Offset(number));
                        Some(Held::MemberOf(number))
                    }
                    _ => None,
                };
                Some((to, value))
            }
            (0, 0x69 | 0x6B, _) => {
                if memory {
                    if let Some(factor) = immediate_of(bytes) {
                        seen.push(Seen::Multiplied(factor));
                    }
                }
                Some((operand.reg, None))
            }
            // `xor` of a register with itself makes zero.
            (0, 0x31 | 0x33, false) if operand.base == Some(operand.reg) => {
                Some((operand.reg, Some(Held::Number(0))))
            }
            // `mov r64, simm32` and `mov r32, imm32` into a register.
            (0, 0xC7, false) => {
                let value = immediate_of(bytes).map(|value| match wide {
                    true => value,
                    false => value & 0xFFFF_FFFF,
                });
                operand.base.map(|to| (to, value.map(Held::Number)))
            }
            // `or r64, -1`, another way to write all ones.
            (0, 0x83, false) if wide && operand.reg & 7 == 1 && immediate_of(bytes) == Some(-1) => {
                operand.base.map(|to| (to, Some(Held::Number(-1))))
            }
            _ => {
                for register in code.written(Some(operand)).into_iter().flatten() {
                    held.remove(&register);
                }
                None
            }
        };
        if let Some((register, value)) = written {
            match value {
                Some(value) => held.insert(register, value),
                None => held.remove(&register),
            };
        }
    }
    seen
}

/// What `AutocompleteClassifier::Classify` shows of the classifier, the input it builds and the
/// controller it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClassifyReads {
    controller: i64,
    scheme_classifier: i64,
    input_new: u32,
    page_argument: u64,
    input_drop: u32,
    prevent_inline: i64,
    omit_asynchronous: i64,
    published_result: i64,
    match_assign: u32,
}

/// Reads `AutocompleteClassifier::Classify` as its source writes it:
///
/// ```text
/// AutocompleteInput input(text, page_classification, *scheme_classifier_);
/// input.set_prevent_inline_autocomplete(true);
/// input.set_in_keyword_mode(in_keyword_mode);
/// input.set_allow_exact_keyword_match(allow_exact_keyword_match);
/// input.set_omit_asynchronous_matches(true);
/// controller_->Start(input);
/// auto* default_match = controller_->result().default_match();
/// ...
/// *match = *default_match;
/// ```
///
/// The one call to `start` takes the controller, a member of `this`, and the input, an object on
/// the stack. The constructor is the last call before it that takes the input as `this`, and the
/// destructor the first one after it. The scheme classifier is the one member of `this` loaded
/// between the call before the constructor and the constructor. A constructor that takes a cursor
/// position first gets `std::u16string::npos`, all ones, in `r8`, and the page classification
/// after it. The two flags set to true are the two one-byte stores of 1 into the input between
/// the constructor and `start`: `prevent_inline_autocomplete_` first, `omit_asynchronous_matches_`
/// last. Right after `start`, `published_result_` is read from the controller: as the address the
/// call to `default_match` gets, the controller plus a number, or as its first word. Where that
/// call is inlined, the code multiplies the vector's second word, its size, by the size of a
/// match, and the vector starts a word before it. The copy assignment is the first call after
/// `start` whose `this` is the `match` argument.
fn classify_reads(ops: &[(u32, Vec<u8>)], start: u32) -> Result<ClassifyReads, String> {
    let seen = seen_in(ops);
    // Each call: where it is among what was seen, its target, and what `rcx`, `rdx` and `r8` held.
    type Call = (usize, u32, Option<Held>, Option<Held>, Option<Held>);
    let calls: Vec<Call> = seen
        .iter()
        .enumerate()
        .filter_map(|(index, each)| match *each {
            Seen::Call {
                target,
                rcx,
                rdx,
                r8,
            } => Some((index, target, rcx, rdx, r8)),
            _ => None,
        })
        .collect();
    let starts: Vec<&Call> = calls.iter().filter(|call| call.1 == start).collect();
    let [only] = starts.as_slice() else {
        return Err(format!("{} calls to start, not one", starts.len()));
    };
    let (at_start, _, on, given, _) = **only;
    let controller = match on {
        Some(Held::Member(member)) => member,
        other => return Err(format!("start runs on {other:?}, not on a member of this")),
    };
    let input = match given {
        Some(Held::Stack(offset)) => offset,
        other => {
            return Err(format!(
                "start is given {other:?}, not an object on the stack"
            ))
        }
    };
    let &(new_at, input_new, _, _, r8) = calls
        .iter()
        .rfind(|call| call.0 < at_start && call.2 == Some(Held::Stack(input)))
        .ok_or("no call before start builds the input")?;
    let page_argument = match r8 {
        Some(Held::Number(-1)) => 3,
        _ => 2,
    };
    let previous = calls
        .iter()
        .filter(|call| call.0 < new_at)
        .map(|call| call.0)
        .next_back()
        .map_or(0, |index| index + 1);
    let schemes: BTreeSet<i64> = seen[previous..new_at]
        .iter()
        .filter_map(|each| match *each {
            Seen::LoadThis(member) => Some(member),
            _ => None,
        })
        .collect();
    let scheme_classifier = one(&schemes, "members of this loaded before the input is built")?;
    let flags: Vec<i64> = seen[new_at + 1..at_start]
        .iter()
        .filter_map(|each| match *each {
            Seen::StoreByte {
                base: Some(Held::Stack(offset)),
                displacement,
                value: Some(Held::Number(1)),
            } => Some(offset + displacement - input),
            _ => None,
        })
        .collect();
    let [prevent_inline, omit_asynchronous] = flags.as_slice() else {
        return Err(format!(
            "{} stores of true into the input before start, not two",
            flags.len()
        ));
    };
    let mut published_result = None;
    for each in &seen[at_start + 1..] {
        match *each {
            Seen::Call { .. } => break,
            Seen::AddedTo { member, number } if member == controller => {
                published_result = Some(number);
                break;
            }
            Seen::FromMember {
                member,
                displacement,
                multiplied,
            } if member == controller => {
                published_result = Some(match multiplied {
                    Some(_) => displacement - 8,
                    None => displacement,
                });
                break;
            }
            _ => {}
        }
    }
    let published_result =
        published_result.ok_or("the controller's result is not read right after start")?;
    let after: Vec<&Call> = calls.iter().filter(|call| call.0 > at_start).collect();
    let input_drop = after
        .iter()
        .find(|call| call.2 == Some(Held::Stack(input)))
        .map(|call| call.1)
        .ok_or("no call after start takes the input")?;
    let match_assign = after
        .iter()
        .find(|call| call.2 == Some(Held::Argument(CLASSIFY_MATCH_ARGUMENT)))
        .map(|call| call.1)
        .ok_or("no call after start takes the match argument")?;
    Ok(ClassifyReads {
        controller,
        scheme_classifier,
        input_new,
        page_argument,
        input_drop,
        prevent_inline: *prevent_inline,
        omit_asynchronous: *omit_asynchronous,
        published_result,
        match_assign,
    })
}

/// What the copy assignment of `AutocompleteMatch` shows of a match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MatchReads {
    destination: i64,
    contents: i64,
    description: i64,
    size: i64,
}

/// Reads `AutocompleteMatch::operator=(const AutocompleteMatch&)`, which assigns the members in
/// the order the class declares them. Its member calls take the address of a member of `this`.
/// The first one assigns `fill_into_edit`, a `std::u16string`. The first member call to another
/// function assigns `destination_url`, the first `GURL`, since only strings and plain values come
/// before it. `contents`, `contents_class`, `description`, `description_class`,
/// `description_for_shortcuts` and `description_class_for_shortcuts` follow each other three
/// words apart: strings assigned by the string function and lists of classifications by another,
/// six calls in a row, and only once. `duplicate_matches` is a `std::vector<AutocompleteMatch>`
/// whose end is its size times the size of a match: that factor is larger than every member
/// offset the function uses, and no other factor is.
fn match_assign_reads(ops: &[(u32, Vec<u8>)]) -> Result<MatchReads, String> {
    let seen = seen_in(ops);
    let members: Vec<(i64, u32)> = seen
        .iter()
        .filter_map(|each| match *each {
            Seen::Call {
                target,
                rcx: Some(Held::MemberOf(member)),
                ..
            } => Some((member, target)),
            _ => None,
        })
        .collect();
    let &(_, string) = members.first().ok_or("it makes no call on a member")?;
    let destination = members
        .iter()
        .find(|(_, target)| *target != string)
        .map(|(member, _)| *member)
        .ok_or("every member call assigns a string")?;
    let mut runs = BTreeSet::new();
    for (index, window) in members.windows(6).enumerate() {
        let (first, list) = (window[0].0, window[1].1);
        let fits = list != string
            && window.iter().enumerate().all(|(step, (member, target))| {
                *member == first + MATCH_TEXT_STEP * step as i64
                    && *target == if step % 2 == 0 { string } else { list }
            });
        if fits {
            runs.insert((first, index));
        }
    }
    let contents = match runs.len() {
        1 => runs.iter().next().map(|run| run.0).unwrap_or_default(),
        count => {
            return Err(format!(
                "{count} runs of three strings with their classifications, not one"
            ))
        }
    };
    let largest = seen
        .iter()
        .filter_map(|each| match *each {
            Seen::Offset(offset) => Some(offset),
            _ => None,
        })
        .chain(members.iter().map(|(member, _)| *member))
        .max()
        .ok_or("it uses no member")?;
    let sizes: BTreeSet<i64> = seen
        .iter()
        .filter_map(|each| match *each {
            Seen::Multiplied(factor) if factor > largest => Some(factor),
            _ => None,
        })
        .collect();
    let size = one(&sizes, "factors larger than every member offset")?;
    Ok(MatchReads {
        destination,
        contents,
        description: contents + 2 * MATCH_TEXT_STEP,
        size,
    })
}

impl Finder<'_, '_, '_> {
    fn value(&mut self, path: &str) -> Result<u64, String> {
        if let Some(done) = self.done.get(path) {
            return done.clone();
        }
        let Some(description) = self.by_path.get(path).copied() else {
            return Err(format!("{path} has no description"));
        };
        if self.busy.len() > PATH_DEPTH || !self.busy.insert(path.to_owned()) {
            return Err(format!("{path} is needed to find itself"));
        }
        let result = self.run(&description.how);
        self.busy.remove(path);
        self.done.insert(path.to_owned(), result.clone());
        result
    }

    /// An address another value found.
    fn need(&mut self, path: &str) -> Result<u32, String> {
        if !self.by_path.contains_key(path) {
            return Err(format!("needs {path}, which has no description"));
        }
        let value = self
            .value(path)
            .map_err(|_| format!("needs {path}, which was not found"))?;
        u32::try_from(value).map_err(|_| format!("{path} {value:#x} is not an address"))
    }

    fn run(&mut self, how: &How) -> Result<u64, String> {
        let pe = self.pe;
        match how {
            How::Class { names, part, slot } => {
                let tables = self.class_tables_of(names, *part);
                let table = one(&tables, "class tables")?;
                match slot {
                    None => Ok(u64::from(table)),
                    Some(slot) => self.slot_function(table, *slot).map(u64::from),
                }
            }
            How::Trace {
                texts,
                also,
                named_static,
                outside_tables,
                smallest_lead,
                steps,
            } => {
                let mut function =
                    self.holder(texts, also, *named_static, *outside_tables, *smallest_lead)?;
                for step in steps {
                    function = self.step(function, step)?;
                }
                Ok(u64::from(function))
            }
            How::From { function, steps } => {
                let mut function = self.need(function)?;
                for step in steps {
                    function = self.step(function, step)?;
                }
                Ok(u64::from(function))
            }
            How::SlotAdd { slot, add } => {
                let slot = self.need(slot)?;
                let moved = i64::from(slot) + i64::from(*add);
                if !(0..i64::from(TABLE_SLOTS)).contains(&moved) {
                    return Err(format!(
                        "slot {slot} moved by {add} is {moved}, outside the {TABLE_SLOTS} slots read"
                    ));
                }
                Ok(moved as u64)
            }
            How::SlotWith { function, at, slot } => {
                let (function, at, slot) = (self.need(function)?, self.need(at)?, self.need(slot)?);
                let last = at.max(slot);
                if last >= TABLE_SLOTS {
                    return Err(format!("slot {last} is past the {TABLE_SLOTS} slots read"));
                }
                let mut found = BTreeSet::new();
                for word in self.words_holding(function) {
                    let Some(table) = word.checked_sub(at * 8) else {
                        continue;
                    };
                    // Every slot up to both must be code, so both lie inside one table.
                    if self.slot_function(table, last).is_err() {
                        continue;
                    }
                    found.extend(pe.pointer_rva(table + slot * 8));
                }
                one(&found, "functions in that slot of the tables that hold it").map(u64::from)
            }
            How::Linked {
                calls,
                called_by_texts,
                only_call,
                virtual_slots,
                called_by,
            } => self
                .linked(
                    calls.as_deref(),
                    called_by_texts.as_deref(),
                    *only_call,
                    virtual_slots.as_deref(),
                    called_by.as_deref(),
                )
                .map(u64::from),
            How::CalledWith { texts, lead } => self.called_with(texts, *lead).map(u64::from),
            How::ClassCalling { names, part, calls } => {
                let calls = self.need(calls)?;
                let tables = self.named_tables(names, *part)?;
                self.class_calling(&tables, calls).map(u64::from)
            }
            How::ClassConstructor { names, part } => {
                let tables = self.named_tables(names, *part)?;
                self.constructor_of(&tables).map(u64::from)
            }
            How::ClassDestructorSlot { names, part } => {
                let tables = self.named_tables(names, *part)?;
                self.destructor_slot_of(&tables).map(u64::from)
            }
            How::TableOf { function, slot } => {
                let function = self.need(function)?;
                let holders = self.words_holding(function);
                let word = one(&holders, "class table words that hold it")?;
                let table = word
                    .checked_sub(slot * 8)
                    .ok_or("the slot lies before the section")?;
                // Every slot up to it must be code, so the slot lies inside one table.
                self.slot_function(table, *slot)?;
                Ok(u64::from(table))
            }
            How::TableSlot { table, slot } => {
                let table = self.need(table)?;
                self.slot_function(table, *slot).map(u64::from)
            }
            How::SlotOf { table, function } => {
                let (table_at, function_at) = (self.need(table)?, self.need(function)?);
                let mut slots = BTreeSet::new();
                for slot in 0..TABLE_SLOTS {
                    match pe.pointer_rva(table_at + slot * 8) {
                        Some(entry) if pe.is_code(entry) => {
                            if entry == function_at {
                                slots.insert(slot);
                            }
                        }
                        _ => break,
                    }
                }
                let slot = one(&slots, "slots that hold it")?;
                // The recipe's own check, so the finder and a recipe agree on a slot.
                row_recipe::slot_in(
                    pe,
                    (table.as_str(), table_at),
                    (function.as_str(), function_at),
                )
                .and_then(|recipe| match recipe == u64::from(slot) {
                    true => Ok(recipe),
                    false => Err(format!("the recipe reads slot {recipe}, not {slot}")),
                })
            }
            How::SlotHeld { function } => {
                let function = self.need(function)?;
                self.slot_held(function).map(u64::from)
            }
            How::SlotIn { table, slot } => {
                let (table_at, slot) = (self.need(table)?, self.need(slot)?);
                if slot >= TABLE_SLOTS {
                    return Err(format!("slot {slot} is past the {TABLE_SLOTS} slots read"));
                }
                self.slot_function(table_at, slot).map(u64::from)
            }
            How::FirstLoad { function } => {
                let at = self.need(function)?;
                row_recipe::member_read_by(pe, (function.as_str(), at))
            }
            How::RectMember { function } => {
                let at = self.need(function)?;
                self.rect_member(at)
            }
            How::AllocationSize { constructor } => {
                let at = self.need(constructor)?;
                row_recipe::allocation_size(pe, (constructor.as_str(), at))
            }
            How::ThisMember { function, width } => {
                let at = self.need(function)?;
                self.this_member(at, *width)
            }
            How::TestedBeforeText { texts } => self.tested_before_text(texts).map(u64::from),
            How::CalledNextAfter {
                function,
                called_by_texts,
                callers_least,
            } => self
                .called_next_after(function, called_by_texts, *callers_least)
                .map(u64::from),
            How::Agreed { values } => {
                // A way that finds nothing says nothing. The ways that find a value must agree.
                let mut given = BTreeSet::new();
                for path in values {
                    if let Ok(value) = self.value(path) {
                        given.insert(value);
                    }
                }
                one(&given, "values the descriptions of it give")
            }
            How::TableAfterText { texts, also } => {
                self.table_after_text(texts, also).map(u64::from)
            }
            How::VirtualSlot { function } => {
                let at = self.need(function)?;
                let slots: BTreeSet<u32> = self.virtual_slots(at)?.into_iter().collect();
                one(&slots, "slots its virtual calls read").map(u64::from)
            }
            How::MostHeld {
                texts,
                named_static,
                lead,
            } => self.most_held(texts, *named_static, *lead).map(u64::from),
            How::MostCalledAbove {
                texts,
                function,
                up,
                lead,
            } => {
                let start = match function {
                    Some(function) => BTreeSet::from([self.need(function)?]),
                    None => self.users_of(texts, None)?,
                };
                self.most_called_above(start, *up, *lead).map(u64::from)
            }
            How::ClassifyRead {
                function,
                start,
                read,
            } => {
                let (function, start) = (self.need(function)?, self.need(start)?);
                let reads = classify_reads(&self.body(function)?, start)?;
                let offset = |value: i64| {
                    u64::try_from(value).map_err(|_| format!("{value:#x} is no member offset"))
                };
                match read {
                    ClassifyPart::Controller => offset(reads.controller),
                    ClassifyPart::SchemeClassifier => offset(reads.scheme_classifier),
                    ClassifyPart::InputNew => Ok(u64::from(reads.input_new)),
                    ClassifyPart::InputPageArgument => Ok(reads.page_argument),
                    ClassifyPart::InputDrop => Ok(u64::from(reads.input_drop)),
                    ClassifyPart::PreventInline => offset(reads.prevent_inline),
                    ClassifyPart::OmitAsynchronous => offset(reads.omit_asynchronous),
                    ClassifyPart::PublishedResult => offset(reads.published_result),
                    ClassifyPart::MatchAssign => Ok(u64::from(reads.match_assign)),
                }
            }
            How::MatchAssignRead { function, read } => {
                let function = self.need(function)?;
                let reads = match_assign_reads(&self.body(function)?)?;
                let value = match read {
                    MatchPart::Destination => reads.destination,
                    MatchPart::Contents => reads.contents,
                    MatchPart::Description => reads.description,
                    MatchPart::Size => reads.size,
                };
                u64::try_from(value).map_err(|_| format!("{value:#x} is no member offset"))
            }
            How::FillerBeside {
                beside,
                call_sites_least,
                at_most_bytes,
            } => {
                let beside = self.need(beside)?;
                self.filler_beside(beside, *call_sites_least, *at_most_bytes)
                    .map(u64::from)
            }
        }
    }

    /// See `How::FillerBeside`.
    fn filler_beside(&self, beside: u32, least: u32, most: u32) -> Result<u32, String> {
        let beside_callers: BTreeSet<u32> = self
            .call_sites(beside)
            .into_iter()
            .filter_map(|site| self.function_at(site))
            .collect();
        let mut found = BTreeSet::new();
        for function in row_class::branched_to_least(self.pe, least as usize) {
            if self.fills_this(function, most).is_err() {
                continue;
            }
            let sites = self.call_sites(function);
            let near = sites
                .iter()
                .filter(|site| {
                    self.function_at(**site)
                        .is_some_and(|caller| beside_callers.contains(&caller))
                })
                .count();
            if near * 2 > sites.len() {
                found.insert(function);
            }
        }
        one(
            &found,
            "functions that only fill their object and are mostly called beside it",
        )
    }

    /// The instructions of a function, as `walk` reads a listed one, each with its address.
    fn body(&self, function: u32) -> Result<Vec<(u32, Vec<u8>)>, String> {
        let mut ops = Vec::new();
        self.walk(function, WALK_MOST, false, |op| {
            ops.push((op.at, op.bytes.to_vec()));
            true
        })?;
        Ok(ops)
    }

    /// Of the functions `up` levels of callers above `start`, the one called from the most places,
    /// as `How::MostCalledAbove` says.
    fn most_called_above(&self, start: BTreeSet<u32>, up: u32, lead: u32) -> Result<u32, String> {
        let mut level = start;
        for depth in 1..=up {
            let callers: BTreeSet<u32> = level
                .iter()
                .flat_map(|function| self.callers(*function))
                .collect();
            if callers.is_empty() {
                return Err(format!("no function calls level {}", depth - 1));
            }
            if callers.len() > LEVEL_MOST {
                return Err(format!(
                    "level {depth} holds {} functions, more than {LEVEL_MOST}",
                    callers.len()
                ));
            }
            level = callers;
        }
        let counted = level
            .iter()
            .map(|function| (self.call_sites(*function).len(), *function))
            .collect();
        leader(counted, lead).map_err(|counts| match counts {
            None => "no function is left".to_owned(),
            Some((first, second)) => format!(
                "no function {up} levels up is called {lead} times as often as the next: \
                 {first} call sites against {second}"
            ),
        })
    }

    /// Of the listed functions that use the texts, the one the most words outside the code hold,
    /// as `How::MostHeld` says.
    fn most_held(
        &self,
        texts: &[String],
        named_static: Option<u32>,
        lead: u32,
    ) -> Result<u32, String> {
        let places = self.places_of(texts, named_static)?;
        let users: BTreeSet<u32> = row_class::rip_uses(self.pe, &places)
            .iter()
            .filter(|each| !each.word)
            .filter_map(|each| self.function_at(each.at))
            .collect();
        let held = self.holding_counts(&users);
        let counted = users
            .iter()
            .map(|function| (held.get(function).copied().unwrap_or(0), *function))
            .collect();
        leader(counted, lead).map_err(|counts| match counts {
            None => "no listed function uses the texts".to_owned(),
            Some((first, second)) => format!(
                "no function that uses the texts is held {lead} times as often as the next: \
                 {first} words against {second}"
            ),
        })
    }

    /// How many words outside the code hold each of `functions`, read in one pass.
    fn holding_counts(&self, functions: &BTreeSet<u32>) -> BTreeMap<u32, usize> {
        let base = self.pe.image_base();
        let wanted: BTreeSet<u64> = functions
            .iter()
            .map(|function| base + u64::from(*function))
            .collect();
        let mut counts = BTreeMap::new();
        for (_, bytes, is_code) in self.pe.sections() {
            if is_code {
                continue;
            }
            for at in (0..bytes.len().saturating_sub(7)).step_by(8) {
                let word = u64::from_le_bytes(bytes[at..at + 8].try_into().expect("in range"));
                if wanted.contains(&word) {
                    *counts.entry((word - base) as u32).or_default() += 1;
                }
            }
        }
        counts
    }

    /// The function at `slot` of the table at `table`, where every slot up to it is code.
    fn slot_function(&self, table: u32, slot: u32) -> Result<u32, String> {
        let pe = self.pe;
        for each in 0..=slot {
            let entry = pe.pointer_rva(table + each * 8);
            if !entry.is_some_and(|entry| pe.is_code(entry)) {
                return Err(format!(
                    "slot {each} of the table at {table:#x} is not code, so slot {slot} is past its end"
                ));
            }
        }
        pe.pointer_rva(table + slot * 8)
            .ok_or_else(|| format!("slot {slot} of the table at {table:#x} cannot be read"))
    }

    /// The one slot in which the class tables that hold `function` hold it. A table starts at the
    /// nearest address at or before the word that code loads, as a constructor loads the table it
    /// writes into an object, with nothing but code in the slots between. A word with no such
    /// start is in no table whose start is known, and is left out. Tables that give different
    /// slots give none.
    fn slot_held(&self, function: u32) -> Result<u32, String> {
        let pe = self.pe;
        let mut slots = BTreeSet::new();
        for word in self.words_holding(function) {
            for slot in 0..TABLE_SLOTS {
                let Some(at) = word.checked_sub(slot * 8) else {
                    break;
                };
                if !pe.pointer_rva(at).is_some_and(|entry| pe.is_code(entry)) {
                    break;
                }
                let loaded = row_class::rip_uses(pe, &BTreeSet::from([at]))
                    .iter()
                    .any(|each| !each.word);
                if loaded {
                    slots.insert(slot);
                    break;
                }
            }
        }
        one(&slots, "slots the class tables hold it in")
    }

    /// The class tables of a views class by its class names, every one of them.
    fn class_tables_of(&self, names: &[String], part: Part) -> BTreeSet<u32> {
        let mut tables = BTreeSet::new();
        for name in names {
            let name = match part {
                Part::Object => name.clone(),
                Part::View => format!("{name}#view"),
            };
            tables.extend(row_class::class_tables(self.pe, &name));
        }
        tables
    }

    /// The class tables of a views class, at least one. A subclass that declares no class name of
    /// its own answers its base's, so a name may give the tables of both.
    fn named_tables(&self, names: &[String], part: Part) -> Result<BTreeSet<u32>, String> {
        let tables = self.class_tables_of(names, part);
        match tables.is_empty() {
            true => Err("no class tables".into()),
            false => Ok(tables),
        }
    }

    /// The functions a class table holds, in slot order, up to the first slot that is not code.
    fn table_entries(&self, table: u32) -> Vec<u32> {
        let mut entries = Vec::new();
        for slot in 0..TABLE_SLOTS {
            match self.pe.pointer_rva(table + slot * 8) {
                Some(entry) if self.pe.is_code(entry) => entries.push(entry),
                _ => break,
            }
        }
        entries
    }

    /// Whether a word outside the code holds the function's address, as a class table does.
    fn held(&self, function: u32) -> bool {
        !self.words_holding(function).is_empty()
    }

    /// The one function the tables hold that calls or jumps to `calls`.
    fn class_calling(&self, tables: &BTreeSet<u32>, calls: u32) -> Result<u32, String> {
        let callers = self.callers(calls);
        let calling: BTreeSet<u32> = tables
            .iter()
            .flat_map(|table| self.table_entries(*table))
            .filter(|entry| callers.contains(entry))
            .collect();
        one(&calling, "functions of the class tables that call it")
    }

    /// The functions that write one of the tables into an object, by loading its address, split
    /// into constructors and destructors. Both write the table: a constructor before the object
    /// is used, a destructor before it runs the bases' destructors. A destructor is held by a class
    /// table, as a deleting destructor, or called by a function a class table holds, as the
    /// destructor the deleting destructor calls. A constructor is neither.
    fn writers(&self, tables: &BTreeSet<u32>) -> Result<(BTreeSet<u32>, BTreeSet<u32>), String> {
        let mut writers = BTreeSet::new();
        for each in row_class::rip_uses(self.pe, tables) {
            if each.word {
                continue;
            }
            let function = self.function_at(each.at).ok_or_else(|| {
                format!(
                    "the code at {:#x} that loads a class table lies in no listed function",
                    each.at
                )
            })?;
            writers.insert(function);
        }
        let (destructors, constructors): (BTreeSet<u32>, BTreeSet<u32>) =
            writers.into_iter().partition(|writer| {
                self.held(*writer)
                    || self
                        .callers(*writer)
                        .iter()
                        .any(|caller| self.held(*caller))
            });
        Ok((constructors, destructors))
    }

    /// The class's own constructor: of the constructors that write its tables, the one every other
    /// one calls. A subclass that shares the class name calls its base's constructor first.
    fn constructor_of(&self, tables: &BTreeSet<u32>) -> Result<u32, String> {
        let (constructors, _) = self.writers(tables)?;
        let called: Vec<(u32, BTreeSet<u32>)> = constructors
            .iter()
            .map(|each| (*each, self.callers(*each)))
            .collect();
        let base: BTreeSet<u32> = called
            .iter()
            .filter(|(each, callers)| {
                constructors
                    .iter()
                    .all(|other| other == each || callers.contains(other))
            })
            .map(|(each, _)| *each)
            .collect();
        one(&base, "constructors of the class")
    }

    /// The one slot of the tables whose function is a destructor or calls one: the deleting
    /// destructor, which every class keeps in the slot its first base declared it in.
    fn destructor_slot_of(&self, tables: &BTreeSet<u32>) -> Result<u32, String> {
        let (_, destructors) = self.writers(tables)?;
        let mut deleting = destructors.clone();
        for each in &destructors {
            deleting.extend(self.callers(*each));
        }
        let mut slots = BTreeSet::new();
        for table in tables {
            for (slot, entry) in self.table_entries(*table).into_iter().enumerate() {
                if deleting.contains(&entry) {
                    slots.insert(slot as u32);
                }
            }
        }
        one(&slots, "slots that destroy the object")
    }

    /// The first part of the listed function around an address.
    fn function_at(&self, rva: u32) -> Option<u32> {
        row_class::enclosing(&self.ranges, rva).map(|part| self.pe.primary_part(part))
    }

    /// Where the texts are, or with `named_static`, the statics that keep a pointer to one of them
    /// that many bytes in.
    fn places_of(
        &self,
        texts: &[String],
        named_static: Option<u32>,
    ) -> Result<BTreeSet<u32>, String> {
        let mut places = BTreeSet::new();
        for text in texts {
            places.extend(row_class::texts(self.pe, text));
        }
        if places.is_empty() {
            return Err("the build holds none of the texts".into());
        }
        if let Some(at) = named_static {
            let statics: BTreeSet<u32> = places
                .iter()
                .flat_map(|place| self.words_holding(*place))
                .filter_map(|word| word.checked_sub(at))
                .collect();
            if statics.is_empty() {
                return Err("no static names the text".into());
            }
            places = statics;
        }
        Ok(places)
    }

    /// The functions that load the address of one of the texts, or with `named_static`, of a
    /// static that keeps a pointer to one of them that many bytes in.
    fn users_of(
        &self,
        texts: &[String],
        named_static: Option<u32>,
    ) -> Result<BTreeSet<u32>, String> {
        let places = self.places_of(texts, named_static)?;
        let mut holders = BTreeSet::new();
        for each in row_class::rip_uses(self.pe, &places) {
            if each.word {
                continue;
            }
            let function = self.function_at(each.at).ok_or_else(|| {
                format!(
                    "the code at {:#x} that uses the text lies in no listed function",
                    each.at
                )
            })?;
            holders.insert(function);
        }
        Ok(holders)
    }

    /// The one function that uses one of the texts and every text of `also`, as the options of a
    /// trace description narrow them.
    fn holder(
        &self,
        texts: &[String],
        also: &[String],
        named_static: Option<u32>,
        outside_tables: bool,
        smallest_lead: Option<u32>,
    ) -> Result<u32, String> {
        let mut holders = self.users_of(texts, named_static)?;
        for text in also {
            let users = self.users_of(std::slice::from_ref(text), None)?;
            holders.retain(|function| users.contains(function));
        }
        if outside_tables {
            holders.retain(|function| self.words_holding(*function).is_empty());
        }
        if let (Some(lead), true) = (smallest_lead, holders.len() > 1) {
            let mut sized: Vec<(u32, u32)> = holders
                .iter()
                .map(|function| (self.size(*function), *function))
                .collect();
            sized.sort_unstable();
            let ((least, smallest), (next, _)) = (sized[0], sized[1]);
            if least == 0 || u64::from(least) * u64::from(lead) > u64::from(next) {
                return Err(format!(
                    "no function that uses the text is {lead} times smaller than the others: \
                     {least} bytes against {next}"
                ));
            }
            holders = BTreeSet::from([smallest]);
        }
        one(&holders, "functions that use the text")
    }

    /// Every call site of a function, jumps included.
    fn call_sites(&self, function: u32) -> Vec<u32> {
        row_class::branches_into(self.pe, &BTreeSet::from([function]))
            .into_iter()
            .map(|(site, _)| site)
            .collect()
    }

    /// The functions that call `function`, other than itself.
    fn callers(&self, function: u32) -> BTreeSet<u32> {
        self.call_sites(function)
            .into_iter()
            .filter_map(|site| self.function_at(site))
            .filter(|caller| *caller != function)
            .collect()
    }

    fn address_taken(&self, function: u32) -> bool {
        row_class::rip_uses(self.pe, &BTreeSet::from([function]))
            .iter()
            .any(|each| !each.word)
    }

    /// The bytes of a listed function: its first part and every moved part its code jumps to.
    fn size(&self, function: u32) -> u32 {
        if !self.ranges.contains_key(&function) {
            return 0;
        }
        let mut size = 0u32;
        // Reading every part to its end finds the same parts a walk does.
        let parts = self.walk_parts(function, u32::MAX, &mut |_| true);
        for part in parts.unwrap_or_else(|_| vec![function]) {
            size = size.saturating_add(self.ranges[&part].saturating_sub(part));
        }
        size
    }

    /// Whether `target` lies in a part of `function`, so a jump there stays in the function.
    fn within(&self, function: u32, target: u32) -> bool {
        self.function_at(target) == Some(function)
    }

    /// The function that calls `function` from its only call site, then the one that calls that
    /// one, up to `times` times, while nothing takes the address of the one reached.
    fn sole_caller_up(&self, function: u32, times: u32) -> u32 {
        let mut at = function;
        for _ in 0..times {
            let sites = self.call_sites(at);
            let [site] = sites.as_slice() else {
                break;
            };
            if self.address_taken(at) {
                break;
            }
            match self.function_at(*site) {
                Some(caller) if caller != at => at = caller,
                _ => break,
            }
        }
        at
    }

    fn step(&mut self, function: u32, step: &Step) -> Result<u32, String> {
        match *step {
            Step::SoleCaller(times) => Ok(self.sole_caller_up(function, times)),
            Step::MostCallersLeadAbove { lead, sole } => {
                // Two callers that lead up to the same function count it once.
                let counted: BTreeSet<(usize, u32)> = self
                    .callers(function)
                    .into_iter()
                    .map(|caller| self.sole_caller_up(caller, sole))
                    .map(|above| (self.call_sites(above).len(), above))
                    .collect();
                leader(counted.into_iter().collect(), lead).map_err(|counts| match counts {
                    None => "no callers".into(),
                    Some((first, second)) => format!(
                        "no caller leads by {lead} times once taken up through sole callers: \
                         {first} call sites against {second}"
                    ),
                })
            }
            Step::OnlyCallerAtMostBytes(bytes) => {
                let small: BTreeSet<u32> = self
                    .callers(function)
                    .into_iter()
                    .filter(|caller| (1..=bytes).contains(&self.size(*caller)))
                    .collect();
                one(&small, &format!("callers of at most {bytes:#x} bytes"))
            }
            Step::MostCallersLead(times) => {
                let counted = self
                    .callers(function)
                    .into_iter()
                    .map(|caller| (self.call_sites(caller).len(), caller))
                    .collect();
                leader(counted, times).map_err(|counts| match counts {
                    None => "no callers".into(),
                    Some((first, second)) => format!(
                        "no caller leads by {times} times: {first} call sites against {second}"
                    ),
                })
            }
            Step::CalleeNth(index) => {
                let calls = self.calls_in(function)?;
                calls.get(index).copied().ok_or_else(|| {
                    format!(
                        "{function:#x} makes {} direct calls, not {}",
                        calls.len(),
                        index + 1
                    )
                })
            }
            Step::FirstCallee(_) | Step::LastCallee(_) => {
                let calls: Vec<u32> = self
                    .calls_in(function)?
                    .into_iter()
                    .filter(|callee| !self.is_cookie_check(*callee))
                    .collect();
                let callee = match step {
                    Step::FirstCallee(_) => calls.first(),
                    _ => calls.last(),
                };
                callee
                    .copied()
                    .ok_or_else(|| format!("{function:#x} makes no direct call"))
            }
            Step::CalleeBefore {
                function: ref target,
                back,
            } => {
                let target = self.need(target)?;
                let calls = self.calls_in(function)?;
                let first = calls
                    .iter()
                    .position(|callee| *callee == target)
                    .ok_or_else(|| format!("{function:#x} does not call {target:#x}"))?;
                first.checked_sub(back).map(|at| calls[at]).ok_or_else(|| {
                    format!(
                        "{function:#x} makes {first} direct calls before {target:#x}, not {back}"
                    )
                })
            }
            Step::MostCalledCallee { lead, ref except } => {
                let mut left_out = BTreeSet::new();
                for path in except {
                    left_out.insert(self.need(path)?);
                }
                let callees: BTreeSet<u32> = self
                    .calls_in(function)?
                    .into_iter()
                    .filter(|callee| !left_out.contains(callee) && !self.is_cookie_check(*callee))
                    .collect();
                let counted = callees
                    .into_iter()
                    .map(|callee| (self.call_sites(callee).len(), callee))
                    .collect();
                leader(counted, lead).map_err(|counts| match counts {
                    None => format!("{function:#x} makes no direct call that counts"),
                    Some((first, second)) => format!(
                        "no callee leads by {lead} times: {first} call sites against {second}"
                    ),
                })
            }
            Step::CalleeWithSecondArgument(value) => {
                let mut found = BTreeSet::new();
                // The value `edx` was last set to since the last call, if a `mov edx, imm32` set it.
                let mut argument: Option<u32> = None;
                self.walk(function, WALK_MOST, false, |op| {
                    let Some(code) = Coded::read(op.bytes) else {
                        argument = None;
                        return true;
                    };
                    let operand = code.operand(op.bytes);
                    let target = op.branch(false);
                    if target.is_some() || code.calls(operand) {
                        if let Some(target) = target.filter(|target| self.pe.is_code(*target)) {
                            if argument == Some(value) {
                                found.insert(target);
                            }
                        }
                        argument = None;
                        return true;
                    }
                    if code.written(operand).contains(&Some(ARGUMENT_REGISTER)) {
                        argument = op.sets_second_argument();
                    }
                    true
                })?;
                one(
                    &found,
                    &format!("functions it calls with the second argument {value}"),
                )
            }
            Step::FirstBranch(_) => self
                .branches_in(function)?
                .into_iter()
                .find(|callee| !self.is_cookie_check(*callee))
                .ok_or_else(|| format!("{function:#x} calls or jumps to no function directly")),
            Step::CallSitesLeast(least) => {
                let sites = self.call_sites(function).len();
                match sites >= least as usize {
                    true => Ok(function),
                    false => Err(format!(
                        "{function:#x} is called from {sites} places, not {least} or more"
                    )),
                }
            }
            Step::AtMostBytes(most) => match self.extent(function, most) {
                Some(_) => Ok(function),
                None => Err(format!(
                    "{function:#x} is not a function of at most {most:#x} bytes"
                )),
            },
            Step::CallsItself(_) => match self.calls_in(function)?.contains(&function) {
                true => Ok(function),
                false => Err(format!("{function:#x} does not call itself")),
            },
            Step::Calls(ref target) => {
                let target = self.need(target)?;
                match self.branches_in(function)?.contains(&target) {
                    true => Ok(function),
                    false => Err(format!("{function:#x} does not call {target:#x}")),
                }
            }
            Step::FillsThisAtMostBytes(most) => self.fills_this(function, most).map(|()| function),
        }
    }

    /// The bytes of `function`, when they are at most `most`. A listed function is every part of
    /// it. One the exception table does not list ends after its first return or jump that none
    /// of its own jumps passes over, or at padding no jump passes over: a layout that packs such
    /// functions leaves no padding between them. It has no size when that end is not within
    /// `most` bytes, or an instruction before it cannot be read.
    fn extent(&self, function: u32, most: u32) -> Option<u32> {
        if self.ranges.contains_key(&function) {
            return Some(self.size(function)).filter(|size| (1..=most).contains(size));
        }
        if !self.pe.is_code(function) {
            return None;
        }
        let last = function.checked_add(most)?;
        // The furthest place a jump of the function goes to inside the bound.
        let mut ahead = function;
        let mut at = function;
        loop {
            let bytes = (1..=16usize)
                .rev()
                .find_map(|length| self.pe.read(at, length))?;
            if bytes[0] == 0xCC && ahead < at {
                return Some(at - function).filter(|size| *size > 0);
            }
            let instruction = x64::decode_body(bytes)
                .filter(|instruction| (1..=bytes.len()).contains(&instruction.length))?;
            let op = Op {
                at,
                bytes: &bytes[..instruction.length],
                instruction,
            };
            let end = at.checked_add(op.bytes.len() as u32)?;
            if end > last {
                return None;
            }
            if let Some(target) = op.jump().filter(|target| (end..=last).contains(target)) {
                ahead = ahead.max(target);
            }
            let leaves = match op.one_byte() {
                Some((_, 0xC2 | 0xC3 | 0xE9 | 0xEB, _)) => true,
                Some((_, 0xFF, opcode_at)) => op
                    .bytes
                    .get(opcode_at + 1)
                    .is_some_and(|modrm| matches!((modrm >> 3) & 7, 4 | 5)),
                _ => false,
            };
            at = end;
            if leaves && ahead < at {
                return Some(at - function);
            }
        }
    }

    /// Whether `function` only fills the object it is given: straight code from its first
    /// instruction to its first `ret`, at most `most` bytes, with `mov rax, rcx` in it and no
    /// call, no jump and no conditional jump. A constructor that only gives its members their
    /// first values is compiled so: the object comes in `rcx` and goes back in `rax`. A function
    /// the exception table does not list is read too, as such a function needs no unwind data.
    fn fills_this(&self, function: u32, most: u32) -> Result<(), String> {
        let (mut returns_this, mut ended) = (false, false);
        let mut refused: Option<String> = None;
        self.walk(function, WALK_MOST, true, |op| {
            let end = (op.at + op.bytes.len() as u32).saturating_sub(function);
            if op.at < function || end > most {
                refused = Some(format!("is larger than {most:#x} bytes"));
                return false;
            }
            if matches!(*op.bytes, [0x48, 0x89, 0xC8] | [0x48, 0x8B, 0xC1]) {
                returns_this = true;
            }
            match op.flow() {
                Flow::Straight => true,
                Flow::Leaves if *op.bytes == [0xC3] => {
                    ended = true;
                    false
                }
                _ => {
                    refused = Some(format!("calls or jumps at {:#x}", op.at));
                    false
                }
            }
        })?;
        match (refused, ended, returns_this) {
            (Some(reason), ..) => Err(format!("{function:#x} {reason}")),
            (None, false, _) => Err(format!("{function:#x} does not end in a return")),
            (None, true, false) => Err(format!("{function:#x} does not return its object")),
            (None, true, true) => Ok(()),
        }
    }

    /// Whether `function` is `__security_check_cookie`, which starts by comparing its argument
    /// with the stack cookie the load config names: `cmp rcx, [rip + cookie]`.
    fn is_cookie_check(&self, function: u32) -> bool {
        let (Some(cookie), Some(head)) = (self.cookie, self.pe.read(function, 7)) else {
            return false;
        };
        let relative = i32::from_le_bytes(head[3..7].try_into().expect("four bytes"));
        head[..3] == [0x48, 0x3B, 0x0D]
            && i64::from(function) + 7 + i64::from(relative) == i64::from(cookie)
    }

    /// Reads the instructions of a function in order and gives each to `visit` until it returns
    /// false. A listed function is read part by part, `most` bytes in all: its first part, then
    /// every part the linker moved out of it that its code jumps to, in the order its code first
    /// jumps there. An instruction that cannot be read stops it with the reason. With `leaf`, a
    /// function the exception table does not list is read too, up to the padding after its last
    /// return or jump, or to the first instruction that cannot be read.
    fn walk(
        &self,
        function: u32,
        most: u32,
        leaf: bool,
        mut visit: impl FnMut(&Op) -> bool,
    ) -> Result<(), String> {
        if self.ranges.contains_key(&function) {
            return self.walk_parts(function, most, &mut visit).map(|_| ());
        }
        if !(leaf && self.pe.is_code(function)) {
            return Err(format!("{function:#x} is not a listed function start"));
        }
        self.walk_part(function, LEAF_MOST.min(most), false, &mut visit)
            .map(|_| ())
    }

    /// Reads the parts of a listed function as `walk` describes, and gives the parts it read.
    /// A moved part has unwind data that chains to the function's first part.
    fn walk_parts(
        &self,
        function: u32,
        most: u32,
        visit: &mut dyn FnMut(&Op) -> bool,
    ) -> Result<Vec<u32>, String> {
        let mut parts = vec![function];
        let mut left = most;
        let mut next = 0;
        while next < parts.len() && left > 0 {
            let part = parts[next];
            next += 1;
            let length = self.ranges[&part].saturating_sub(part).min(left);
            left -= length;
            let mut jumps = Vec::new();
            let go_on = self.walk_part(part, length, true, &mut |op| {
                jumps.extend(op.jump());
                visit(op)
            })?;
            for target in jumps {
                let Some(moved) = row_class::enclosing(&self.ranges, target) else {
                    continue;
                };
                if !parts.contains(&moved) && self.pe.primary_part(moved) == function {
                    parts.push(moved);
                }
            }
            if !go_on {
                break;
            }
        }
        Ok(parts)
    }

    /// Reads `length` bytes of code at `start`. A listed part is read to its end, and an
    /// instruction that cannot be read stops it with the reason. Gives false once `visit` did.
    fn walk_part(
        &self,
        start: u32,
        length: u32,
        listed: bool,
        visit: &mut dyn FnMut(&Op) -> bool,
    ) -> Result<bool, String> {
        let bytes = self
            .pe
            .read(start, length as usize)
            .ok_or_else(|| format!("{start:#x} cannot be read"))?;
        let mut at = 0;
        while at < bytes.len() {
            if !listed && bytes[at] == 0xCC {
                break;
            }
            let Some(instruction) =
                x64::decode_body(&bytes[at..]).filter(|instruction| instruction.length > 0)
            else {
                if !listed {
                    break;
                }
                return Err(format!(
                    "an instruction at {:#x} cannot be read",
                    start + at as u32
                ));
            };
            let end = at + instruction.length;
            if end > bytes.len() {
                break;
            }
            let op = Op {
                at: start + at as u32,
                bytes: &bytes[at..end],
                instruction,
            };
            if !visit(&op) {
                return Ok(false);
            }
            let leaves = matches!(op.one_byte(), Some((_, 0xC3 | 0xE9 | 0xEB, _)));
            at = end;
            if !listed && leaves && bytes.get(at).is_none_or(|next| *next == 0xCC) {
                break;
            }
        }
        Ok(true)
    }

    /// The functions `function` calls directly, in the order of its code.
    fn calls_in(&self, function: u32) -> Result<Vec<u32>, String> {
        let mut calls = Vec::new();
        self.walk(function, BODY_MOST, false, |op| {
            calls.extend(op.branch(false).filter(|target| self.pe.is_code(*target)));
            true
        })?;
        Ok(calls)
    }

    /// The code `function` calls or jumps to directly, in the order of its code. A jump into one
    /// of its own parts stays in the function and is left out.
    fn branches_in(&self, function: u32) -> Result<Vec<u32>, String> {
        let mut branches = Vec::new();
        self.walk(function, WALK_MOST, true, |op| {
            branches.extend(
                op.branch(true)
                    .filter(|target| self.pe.is_code(*target) && !self.within(function, *target)),
            );
            true
        })?;
        Ok(branches)
    }

    /// The table slots of the virtual calls of `function`, in order. Under Control Flow Guard a
    /// virtual call loads its target with `mov reg, [vptr + slot * 8]` and then calls through the
    /// guard's pointer, `call [rip + guard]`, so the slot is the displacement of the last such
    /// load before it. Without the guard it is `call [vptr + slot * 8]`.
    fn virtual_slots(&self, function: u32) -> Result<Vec<u32>, String> {
        let mut slots = Vec::new();
        let mut loaded: Option<i64> = None;
        self.walk(function, WALK_MOST, true, |op| {
            let Some((rex, opcode, at)) = op.one_byte() else {
                return true;
            };
            match opcode {
                0xE8 => loaded = None,
                0x8B | 0xFF => {
                    let Some(&modrm) = op.bytes.get(at + 1) else {
                        return true;
                    };
                    let (mode, reg, rm) = (modrm >> 6, (modrm >> 3) & 7, modrm & 7);
                    let from_register = match matches!(mode, 1 | 2) && rm != 4 {
                        true => op.displacement(),
                        false => None,
                    };
                    if opcode == 0x8B {
                        if rex & 8 != 0 && from_register.is_some() {
                            loaded = from_register;
                        }
                    } else if matches!(reg, 2 | 4) {
                        let through_guard = mode == 0 && rm == 5;
                        let slot = if through_guard { loaded } else { from_register };
                        if let Some(slot) = slot.filter(|slot| *slot >= 0 && slot % 8 == 0) {
                            slots.push((slot / 8) as u32);
                        }
                        loaded = None;
                    }
                }
                _ => {}
            }
            true
        })?;
        Ok(slots)
    }

    /// The member of `this` that `function` compares with the `gfx::Rect` its argument points at,
    /// read in its straight code from its start to its first call, jump or return. `this` comes in
    /// `rcx` and the argument in `rdx`, and a 64-bit `mov` may copy either to another register
    /// first. The member is where the first load from `this` reads. Its check: from there the
    /// loads from `this` cover a whole rect, its origin and its size, and the loads from the
    /// argument cover the whole rect it points at.
    fn rect_member(&self, function: u32) -> Result<u64, String> {
        let mut this = BTreeSet::from([THIS_REGISTER]);
        let mut argument = BTreeSet::from([ARGUMENT_REGISTER]);
        let (mut from_this, mut from_argument) = (Vec::new(), Vec::new());
        self.walk(function, WALK_MOST, false, |op| {
            let Some(code) = Coded::read(op.bytes) else {
                return false;
            };
            let operand = code.operand(op.bytes);
            if code.leaves(operand) {
                return false;
            }
            if let (Some(width), Some(operand)) = (code.load_width(), operand) {
                match operand.base.filter(|_| operand.mode != 3) {
                    Some(base) if this.contains(&base) => {
                        from_this.push((operand.displacement, width));
                    }
                    Some(base) if argument.contains(&base) => {
                        from_argument.push((operand.displacement, width));
                    }
                    _ => {}
                }
            }
            match code.copied(operand) {
                Some((from, to)) => {
                    for held in [&mut this, &mut argument] {
                        if held.contains(&from) {
                            held.insert(to);
                        } else {
                            held.remove(&to);
                        }
                    }
                }
                None => {
                    for register in code.written(operand).into_iter().flatten() {
                        this.remove(&register);
                        argument.remove(&register);
                    }
                }
            }
            true
        })?;
        let &(first, _) = from_this.first().ok_or_else(|| {
            format!("{function:#x} reads no member of this before it calls, jumps or returns")
        })?;
        if !covers(&from_this, first) {
            return Err(format!(
                "the loads from this from {first:#x} do not cover a rect: {from_this:x?}"
            ));
        }
        if !covers(&from_argument, 0) {
            return Err(format!(
                "the loads from the argument do not cover a rect: {from_argument:x?}"
            ));
        }
        u64::try_from(first).map_err(|_| format!("{first:#x} is no member offset"))
    }

    /// The function `function` calls next after the code at `site`, before it returns or jumps
    /// away, if any.
    fn next_call_after(&self, function: u32, site: u32) -> Result<Option<u32>, String> {
        let mut next = None;
        // A moved part may lie before the first part, so the code after the site is the code read
        // after the instruction at the site, not the code at higher addresses.
        let mut passed = false;
        self.walk(function, WALK_MOST, false, |op| {
            if !passed {
                passed = op.holds(site);
                return true;
            }
            if let Some(target) = op.branch(false) {
                next = Some(target).filter(|target| self.pe.is_code(*target));
                return false;
            }
            !matches!(op.one_byte(), Some((_, 0xC3 | 0xE9, _)))
        })?;
        Ok(next)
    }

    fn linked(
        &mut self,
        calls: Option<&str>,
        called_by_texts: Option<&[String]>,
        only_call: bool,
        virtual_slots: Option<&[u32]>,
        called_by: Option<&str>,
    ) -> Result<u32, String> {
        let calls = calls.map(|path| self.need(path)).transpose()?;
        let called_by = called_by.map(|path| self.need(path)).transpose()?;
        let pool = match called_by_texts {
            Some(texts) => {
                let mut pool = BTreeSet::new();
                for holder in self.users_of(texts, None)? {
                    pool.extend(self.branches_in(holder)?);
                }
                Some(pool)
            }
            None => None,
        };
        let candidates: BTreeSet<u32> = match (calls, pool) {
            (Some(calls), Some(pool)) => self.callers(calls).intersection(&pool).copied().collect(),
            (Some(calls), None) => self.callers(calls),
            (None, Some(pool)) => pool,
            (None, None) => return Err("names no function it calls and no texts".into()),
        };
        let called_by = match called_by {
            Some(caller) => Some(
                self.branches_in(caller)?
                    .into_iter()
                    .collect::<BTreeSet<_>>(),
            ),
            None => None,
        };
        let mut linked = BTreeSet::new();
        for candidate in candidates {
            let branches: BTreeSet<u32> = self.branches_in(candidate)?.into_iter().collect();
            if calls.is_some_and(|calls| !branches.contains(&calls)) {
                continue;
            }
            if only_call && branches.len() != usize::from(calls.is_some()) {
                continue;
            }
            if let Some(wanted) = virtual_slots {
                if self.virtual_slots(candidate)? != wanted {
                    continue;
                }
            }
            if called_by
                .as_ref()
                .is_some_and(|callees| !callees.contains(&candidate))
            {
                continue;
            }
            linked.insert(candidate);
        }
        one(&linked, "functions linked that way")
    }

    fn called_with(&self, texts: &[String], lead: u32) -> Result<u32, String> {
        let mut places = BTreeSet::new();
        for text in texts {
            places.extend(row_class::texts(self.pe, text));
        }
        if places.is_empty() {
            return Err("the build holds none of the texts".into());
        }
        let mut fed: BTreeMap<u32, usize> = BTreeMap::new();
        for each in row_class::rip_uses(self.pe, &places) {
            if each.word {
                continue;
            }
            let Some(function) = self.function_at(each.at) else {
                continue;
            };
            if let Some(next) = self.next_call_after(function, each.at)? {
                *fed.entry(next).or_default() += 1;
            }
        }
        let counted = fed
            .into_iter()
            .map(|(function, uses)| (uses, function))
            .collect();
        leader(counted, lead).map_err(|counts| match counts {
            None => "no call follows a use of the texts".into(),
            Some((first, second)) => format!(
                "no function is called after a use of the texts {lead} times as often as the \
                 next: {first} uses against {second}"
            ),
        })
    }

    /// The one member of `this` that `function` reads with a load of `width` bytes. The reader
    /// goes through the whole body in the order of its code. `this` comes in `rcx`; a 64-bit `mov`
    /// copies it to another register, a write ends it in that register, and a call ends it in the
    /// registers a call may change.
    fn this_member(&self, function: u32, width: i64) -> Result<u64, String> {
        let mut this = BTreeSet::from([THIS_REGISTER]);
        let mut members = BTreeSet::new();
        self.walk(function, WALK_MOST, true, |op| {
            let Some(code) = Coded::read(op.bytes) else {
                return true;
            };
            let operand = code.operand(op.bytes);
            if code.load_width() == Some(width) {
                if let Some(operand) = operand.filter(|operand| operand.mode != 3) {
                    if operand.base.is_some_and(|base| this.contains(&base)) {
                        members.insert(operand.displacement);
                    }
                }
            }
            if code.calls(operand) {
                this.retain(|register| !CALL_CHANGES.contains(register));
                return true;
            }
            match code.copied(operand) {
                Some((from, to)) => {
                    if this.contains(&from) {
                        this.insert(to);
                    } else {
                        this.remove(&to);
                    }
                }
                None => {
                    for register in code.written(operand).into_iter().flatten() {
                        this.remove(&register);
                    }
                }
            }
            true
        })?;
        let member = one(
            &members,
            &format!("members of this it reads {width} bytes of"),
        )?;
        u64::try_from(member).map_err(|_| format!("{member:#x} is no member offset"))
    }

    /// See `How::TestedBeforeText`.
    fn tested_before_text(&self, texts: &[String]) -> Result<u32, String> {
        let mut places = BTreeSet::new();
        for text in texts {
            places.extend(row_class::texts(self.pe, text));
        }
        if places.is_empty() {
            return Err("the build holds none of the texts".into());
        }
        let mut found = BTreeSet::new();
        for each in row_class::rip_uses(self.pe, &places) {
            if each.word {
                continue;
            }
            let holder = self.function_at(each.at).ok_or_else(|| {
                format!(
                    "the code at {:#x} that uses the text lies in no listed function",
                    each.at
                )
            })?;
            let mut flows: Vec<(u32, Flow)> = Vec::new();
            self.walk(holder, WALK_MOST, false, |op| {
                flows.push((op.at, op.flow()));
                true
            })?;
            let used = flows
                .iter()
                .position(|(at, _)| *at == each.at)
                .ok_or_else(|| {
                    format!(
                        "the use at {:#x} lies outside the code read for {holder:#x}",
                        each.at
                    )
                })?;
            let straight = |from: usize| {
                flows[from..used]
                    .iter()
                    .all(|(_, flow)| *flow == Flow::Straight)
            };
            for (index, (_, flow)) in flows.iter().enumerate() {
                let Flow::Call(callee) = *flow else {
                    continue;
                };
                if !self.pe.is_code(callee) {
                    continue;
                }
                let Some(branch) =
                    (index + 1..flows.len()).find(|next| flows[*next].1 != Flow::Straight)
                else {
                    continue;
                };
                let Flow::Conditional(target) = flows[branch].1 else {
                    continue;
                };
                let taken = flows
                    .iter()
                    .position(|(at, _)| *at == target)
                    .is_some_and(|to| to <= used && straight(to));
                let falls = branch < used && straight(branch + 1);
                if taken || falls {
                    found.insert(callee);
                }
            }
        }
        one(&found, "functions whose result decides the use of the text")
    }

    /// See `How::CalledNextAfter`.
    fn called_next_after(
        &mut self,
        function: &str,
        texts: &[String],
        callers_least: u32,
    ) -> Result<u32, String> {
        let function = self.need(function)?;
        let holders = self.users_of(texts, None)?;
        let mut pool = BTreeSet::new();
        for holder in &holders {
            pool.extend(self.branches_in(*holder)?);
        }
        // Each function called next, with the callers that call it so.
        let mut next: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for site in self.call_sites(function) {
            let Some(caller) = self.function_at(site) else {
                continue;
            };
            if caller == function || holders.contains(&caller) {
                continue;
            }
            if let Some(callee) = self.next_call_after(caller, site)? {
                next.entry(callee).or_default().insert(caller);
            }
        }
        let both: BTreeSet<u32> = next
            .iter()
            .filter(|(callee, callers)| {
                pool.contains(*callee) && callers.len() >= callers_least as usize
            })
            .map(|(callee, _)| *callee)
            .collect();
        let what = match callers_least {
            0 | 1 => {
                "functions called next after it that the code using the texts calls".to_owned()
            }
            least => format!(
                "functions called next after it by {least} callers or more that the code using \
                 the texts calls"
            ),
        };
        one(&both, &what)
    }

    /// See `How::TableAfterText`.
    fn table_after_text(&self, texts: &[String], also: &[String]) -> Result<u32, String> {
        let holder = self.holder(texts, also, None, false, None)?;
        let mut places = BTreeSet::new();
        for text in texts {
            places.extend(row_class::texts(self.pe, text));
        }
        let uses: Vec<u32> = row_class::rip_uses(self.pe, &places)
            .into_iter()
            .filter(|each| !each.word && self.function_at(each.at) == Some(holder))
            .map(|each| each.at)
            .collect();
        // The first use in the order the code is read, which is not the lowest address once a
        // part of the function was moved before its first part.
        let (mut used, mut table) = (false, None);
        self.walk(holder, WALK_MOST, false, |op| {
            if !used {
                used = uses.iter().any(|at| op.holds(*at));
                return true;
            }
            table = op.loads_table(self.pe);
            table.is_none()
        })?;
        if !used {
            return Err(format!("{holder:#x} uses none of the texts in its code"));
        }
        table.ok_or_else(|| format!("{holder:#x} loads no class table after the text"))
    }

    /// Every pointer-sized word outside the code that holds the address `rva`, a function's or a
    /// text's.
    fn words_holding(&self, rva: u32) -> BTreeSet<u32> {
        let wanted = self.pe.image_base() + u64::from(rva);
        let mut found = BTreeSet::new();
        for (base, bytes, is_code) in self.pe.sections() {
            if is_code {
                continue;
            }
            for at in (0..bytes.len().saturating_sub(7)).step_by(8) {
                let word = u64::from_le_bytes(bytes[at..at + 8].try_into().expect("in range"));
                if word == wanted {
                    found.insert(base + at as u32);
                }
            }
        }
        found
    }
}

/// The group a value is reported in: its feature, or the window, whose values have no switch.
pub fn group_of(path: &str) -> &'static str {
    match path.strip_prefix("frame.") {
        Some(_) => WINDOW,
        None => crate::row_features::feature_of(path).map_or(WINDOW, |feature| feature.name),
    }
}

/// The group of the values the window cannot do without.
pub const WINDOW: &str = "window";

/// How many values of each group were found and not found, and which.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct GroupReport {
    pub found: Vec<String>,
    pub not_found: Vec<String>,
    /// Values the finder did not find that the runtime reads in the browser's memory itself, so
    /// a row needs none of them.
    pub left_out: Vec<String>,
}

/// The finder's report on one build, by group. A value not found goes with the left out ones when
/// the runtime finds it itself, or does without it given the values that were found.
pub fn report(found: &Found) -> BTreeMap<String, GroupReport> {
    let row = found.as_row();
    let mut groups: BTreeMap<String, GroupReport> = BTreeMap::new();
    for (path, value) in found.row_values() {
        groups
            .entry(group_of(path).to_owned())
            .or_default()
            .found
            .push(format!("{path}: {value:#x}"));
    }
    for (path, reason) in found
        .not_found
        .iter()
        .filter(|(path, _)| !path.starts_with('_'))
    {
        let group = groups.entry(group_of(path).to_owned()).or_default();
        if crate::row_features::is_reflected_in(&row, path) {
            group.left_out.push(format!("{path}: {reason}"));
        } else {
            group.not_found.push(format!("{path}: {reason}"));
        }
    }
    groups
}

/// How the finder did on one group of a build that has a verified row.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct GroupScore {
    /// Values found and equal to the verified row.
    pub hit: usize,
    /// Values found and different from the verified row, with both. Any is a failure.
    pub wrong: Vec<String>,
    /// Values of the verified row the finder did not find, with the reason.
    pub not_found: Vec<String>,
    /// Values found that the verified row does not hold, so nothing checks them.
    pub unchecked: Vec<String>,
    /// Values of the verified row that were not found and that a row may leave out, with why:
    /// the runtime finds them in the browser's memory, or does not read them in this row.
    pub left_out: Vec<String>,
}

/// The finder's score on a build with a verified row.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Score {
    pub groups: BTreeMap<String, GroupScore>,
}

impl Score {
    /// How many values were found wrong. Must be zero.
    pub fn wrong(&self) -> usize {
        self.groups.values().map(|group| group.wrong.len()).sum()
    }
}

/// The address a build records for what it does not have.
const ABSENT: u64 = 0x7FFF_0000;

/// Row values that are Rivet's choices or public constants, not facts the binary holds.
fn not_of_the_binary(path: &str) -> bool {
    path == "version"
        || path.starts_with("version[")
        || path == "tabs.new_tab_delay_ms"
        || path.starts_with("toolbar.dev.colours")
        || path.contains(".signatures")
        || crate::command_ids::ROW_PATHS.contains(&path)
}

/// Every value of a verified row, `{frame, build}`, by path, but the ones that are no fact of the
/// binary.
fn verified_values(verified: &Value) -> BTreeMap<String, u64> {
    let mut want = BTreeMap::new();
    let mut frame = BTreeMap::new();
    numbers("", &verified["frame"], &mut frame);
    want.extend(
        frame
            .into_iter()
            .map(|(path, value)| (format!("frame.{path}"), value)),
    );
    numbers("", &verified["build"], &mut want);
    want.retain(|path, _| !not_of_the_binary(path));
    for (path, older) in SAME_AS {
        let has_it = want.keys().any(|known| known.starts_with(*path));
        if let (false, Some(value)) = (has_it, want.get(*older).copied()) {
            want.insert((*path).to_owned(), value);
        }
    }
    want
}

/// Values a verified row may keep only under another path, as the same function in a part made
/// before the value had its own. A row from before the security chip had a part of its own keeps
/// the page info function with the address bar's, and a row from before the suggestions used the
/// browser's own autocomplete keeps the functions and members both parts read with the address
/// bar's. The input constructor is left out: the one `Classify` calls may be the one that takes a
/// cursor position, which the older part's constructor calls.
const SAME_AS: &[(&str, &str)] = &[
    ("page_info.show_dialog", "omnibox.show_page_info"),
    ("suggest.browser_context", "omnibox.browser_context"),
    (
        "suggest.classifier_for_profile",
        "omnibox.classifier_for_profile",
    ),
    ("suggest.start", "omnibox.start"),
    ("suggest.input_drop", "omnibox.input_drop"),
    (
        "suggest.input_prevent_inline",
        "omnibox.input_prevent_inline",
    ),
    (
        "suggest.input_omit_asynchronous",
        "omnibox.input_omit_asynchronous",
    ),
    (
        "suggest.controller_published_result",
        "omnibox.controller_published_result",
    ),
    ("suggest.match_size", "omnibox.match_size"),
    ("suggest.match_destination", "omnibox.match_destination"),
    ("suggest.match_contents", "omnibox.match_contents"),
    ("suggest.match_description", "omnibox.match_description"),
];

/// Every number of a row part, by path, as `row_recipe::number` reads it.
fn numbers(path: &str, value: &Value, out: &mut BTreeMap<String, u64>) {
    match value {
        Value::Object(object) => {
            for (key, item) in object {
                let next = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                numbers(&next, item, out);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                numbers(&format!("{path}[{index}]"), item, out);
            }
        }
        _ => {
            if let Some(number) = row_recipe::number(value) {
                out.insert(path.to_owned(), number);
            }
        }
    }
}

/// Compares what the finder found with a verified row, `{frame, build}`, value by value. A
/// verified value the row records as nothing (zero or the absent address) counts only when the
/// finder found something there, which is then wrong.
pub fn score(found: &Found, verified: &Value) -> Score {
    let want = verified_values(verified);
    let found_row = found.as_row();
    let mut score = Score::default();
    for (path, value) in &want {
        let group = score.groups.entry(group_of(path).to_owned()).or_default();
        let nothing = *value == 0 || *value == ABSENT;
        // The verified row may let the runtime do without a value, and so may the values found.
        let why = crate::row_features::left_out_why(&verified["build"], path)
            .or_else(|| crate::row_features::left_out_why(&found_row, path));
        match found.values.get(path) {
            Some(made) if made == value => group.hit += 1,
            Some(made) => group
                .wrong
                .push(format!("{path}: found {made:#x}, verified {value:#x}")),
            None if nothing => {}
            None if why.is_some() => group
                .left_out
                .push(format!("{path}: {}", why.unwrap_or_default())),
            None if crate::row_features::unused(&verified["build"], path).is_some() => {
                let why = crate::row_features::unused(&verified["build"], path).unwrap_or_default();
                group.left_out.push(format!("{path}: unused, {why}"));
            }
            None => group.not_found.push(match found.not_found.get(path) {
                Some(reason) => format!("{path}: {reason}"),
                None => format!("{path}: no description"),
            }),
        }
    }
    for (path, value) in found.row_values() {
        if !want.contains_key(path) {
            score
                .groups
                .entry(group_of(path).to_owned())
                .or_default()
                .unchecked
                .push(format!("{path}: {value:#x}"));
        }
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_module::{
        call, cookie_check, lea, module, module_with_unwind, table, text, with_security_cookie,
    };
    use serde_json::json;

    fn describe(path: &str, how: How) -> Description {
        Description {
            path: path.to_owned(),
            source: vec!["chrome/browser/example.cc".into()],
            tag: "156.0.8078.80".into(),
            note: String::new(),
            how,
        }
    }

    fn trace(texts: &[&str], steps: &[Step]) -> How {
        How::Trace {
            texts: texts.iter().map(|text| (*text).to_owned()).collect(),
            also: Vec::new(),
            named_static: None,
            outside_tables: false,
            smallest_lead: None,
            steps: steps.to_vec(),
        }
    }

    /// `lea rcx, [text]; ret` at `at`.
    fn user(at: u32, text_at: u32) -> Vec<u8> {
        let mut code = lea(at, 1, text_at);
        code.push(0xC3);
        code
    }

    /// `sub rsp, 28h; call to; add rsp, 28h; ret` at `at`: 14 bytes.
    fn caller(at: u32, to: u32) -> Vec<u8> {
        let mut code = vec![0x48, 0x83, 0xEC, 0x28];
        code.extend(call(at + 4, to));
        code.extend([0x48, 0x83, 0xC4, 0x28, 0xC3]);
        code
    }

    #[test]
    fn nfr6_the_checked_in_descriptions_are_valid_and_name_their_source() {
        let all = descriptions().unwrap();
        assert!(all.len() >= 10);
        for description in &all {
            assert!(
                description
                    .source
                    .iter()
                    .all(|file| !file.is_empty() && !file.contains(".dll")),
                "{}",
                description.path
            );
            assert!(
                description.tag.split('.').count() == 4,
                "{}",
                description.path
            );
        }
        // Values measured to be wrong on some build stay without a description.
        for refused in ["omnibox.input_new", "side_panel.toggle"] {
            assert!(all.iter().all(|each| each.path != refused), "{refused}");
        }
        // `ContentsWebView::SetWebContents` was once taken as the first caller of the traced base
        // version, which two functions are. It is now the one function of the class's tables
        // that calls it.
        let set_contents = all
            .iter()
            .find(|each| each.path == "app_window.set_contents")
            .expect("app_window.set_contents is described");
        assert!(matches!(set_contents.how, How::ClassCalling { .. }));
    }

    #[test]
    fn nfr6_a_description_file_is_checked_before_it_is_used() {
        // A value that needs an undescribed one is read, and reported as not found when used.
        let text = json!({"schema": 1, "values": [
            {"path": "a.slot", "source": ["x.h"], "tag": "1.2.3.4", "kind": "slot_of",
             "table": "a.table", "function": "a.function"}
        ]})
        .to_string();
        let waiting = parse(&text).unwrap();
        let bytes = module(&[(0x101000, vec![0xC3])], &[(0x101000, 0x101001)]);
        let pe = PeFile::parse(&bytes).unwrap();
        assert_eq!(
            find(&pe, &waiting).not_found["a.slot"],
            "needs a.table, which has no description"
        );
        assert!(parse(&json!({"schema": 2, "values": []}).to_string()).is_err());
        let twice = json!({"schema": 1, "values": [
            {"path": "a", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "trace", "texts": ["A"]},
            {"path": "a", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "trace", "texts": ["B"]}
        ]})
        .to_string();
        assert!(parse(&twice).unwrap_err().contains("described twice"));
        let unsourced = json!({"schema": 1, "values": [
            {"path": "a", "source": [], "tag": "1.2.3.4", "kind": "trace", "texts": ["A"]}
        ]})
        .to_string();
        assert!(parse(&unsourced).is_err());
        let steps = json!({"schema": 1, "values": [
            {"path": "a", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "trace", "texts": ["A"],
             "steps": [{"sole_caller": 3}, {"only_caller_at_most_bytes": 128},
                       {"most_callers_lead": 10}, {"callee_nth": 2}]}
        ]})
        .to_string();
        assert_eq!(
            parse(&steps).unwrap()[0].how,
            trace(
                &["A"],
                &[
                    Step::SoleCaller(3),
                    Step::OnlyCallerAtMostBytes(128),
                    Step::MostCallersLead(10),
                    Step::CalleeNth(2)
                ]
            )
        );
    }

    #[test]
    fn nfr6_a_trace_name_gives_the_one_function_that_uses_it() {
        let bytes = module(
            &[
                (0x101000, user(0x101000, 0x201000)),
                (0x201000, text("WebContentsImpl::OpenURL")),
            ],
            &[(0x101000, 0x101008)],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let found = find(
            &pe,
            &[describe(
                "navigation.open_url",
                trace(&["WebContentsImpl::OpenURL"], &[]),
            )],
        );
        assert_eq!(found.values["navigation.open_url"], 0x101000);
        // A text the build does not hold gives nothing.
        let found = find(
            &pe,
            &[describe(
                "navigation.open_url",
                trace(&["Other::Name"], &[]),
            )],
        );
        assert!(found.not_found["navigation.open_url"].contains("none of the texts"));
    }

    #[test]
    fn nfr6_a_trace_name_two_functions_use_gives_nothing() {
        let bytes = module(
            &[
                (0x101000, user(0x101000, 0x201000)),
                (0x101100, user(0x101100, 0x201000)),
                (0x201000, text("AutocompleteController::Start")),
            ],
            &[(0x101000, 0x101008), (0x101100, 0x101108)],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let found = find(
            &pe,
            &[describe(
                "omnibox.start",
                trace(&["AutocompleteController::Start"], &[]),
            )],
        );
        assert!(found.values.is_empty());
        assert!(found.not_found["omnibox.start"].starts_with("2 functions"));
    }

    #[test]
    fn nfr6_variations_are_tried_together_and_must_leave_one() {
        let bytes = module(
            &[
                (0x101000, user(0x101000, 0x201000)),
                (0x201000, text("View::LayoutImmediately")),
            ],
            &[(0x101000, 0x101008)],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let how = trace(
            &[
                "View::LayoutImmediately",
                "View::DeprecatedLayoutImmediately",
            ],
            &[],
        );
        let found = find(&pe, &[describe("layout.layout_immediately", how)]);
        assert_eq!(found.values["layout.layout_immediately"], 0x101000);
    }

    #[test]
    fn nfr6_a_moved_part_of_a_function_counts_as_the_function() {
        // The part at 0x101800 continues the function at 0x101000: its unwind data at 0x202000 has
        // the chain flag and ends in the entry of 0x101000.
        let mut unwind = vec![0x04 << 3, 0, 0, 0];
        unwind.extend(0x101000u32.to_le_bytes());
        unwind.extend(0x101010u32.to_le_bytes());
        unwind.extend(0x202100u32.to_le_bytes());
        let bytes = module_with_unwind(
            &[
                (0x101000, vec![0xC3]),
                (0x101800, user(0x101800, 0x201000)),
                (0x201000, text("generate_rgb_vars")),
                (0x202000, unwind),
            ],
            &[
                (0x101000, 0x101010, 0x202100),
                (0x101800, 0x101808, 0x202000),
            ],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        assert_eq!(pe.primary_part(0x101800), 0x101000);
        assert_eq!(pe.primary_part(0x101000), 0x101000);
        let found = find(
            &pe,
            &[describe(
                "side_panel.generate_colors_css",
                trace(&["generate_rgb_vars"], &[]),
            )],
        );
        assert_eq!(found.values["side_panel.generate_colors_css"], 0x101000);
    }

    #[test]
    fn nfr6_a_function_is_read_with_the_parts_moved_out_of_it() {
        // The first part at 0x101800 only jumps to the part at 0x101000, whose unwind data at
        // 0x202000 chains to it, and returns at 0x101805. The moved part lies before it, uses the
        // text, calls three functions and jumps back to the return.
        let mut unwind = vec![0x04 << 3, 0, 0, 0];
        unwind.extend(0x101800u32.to_le_bytes());
        unwind.extend(0x101810u32.to_le_bytes());
        unwind.extend(0x202100u32.to_le_bytes());
        let mut first = vec![0xE9];
        first.extend(((0x101000i64 - 0x101805) as i32).to_le_bytes());
        first.push(0xC3);
        let mut moved = lea(0x101000, 1, 0x201000);
        for (index, to) in [0x101100u32, 0x101200, 0x101300].into_iter().enumerate() {
            moved.extend(call(0x101007 + 5 * index as u32, to));
        }
        let back = 0x101000 + moved.len() as u32;
        moved.push(0xE9);
        moved.extend(((0x101805i64 - i64::from(back) - 5) as i32).to_le_bytes());
        let moved_end = 0x101000 + moved.len() as u32;
        let bytes = module_with_unwind(
            &[
                (0x101000, moved),
                (0x101100, vec![0xC3]),
                (0x101200, vec![0xC3]),
                (0x101300, vec![0xC3]),
                (0x101800, first),
                (0x201000, text("MovedText")),
                (0x202000, unwind),
            ],
            &[
                (0x101000, moved_end, 0x202000),
                (0x101100, 0x101101, 0x202100),
                (0x101200, 0x101201, 0x202100),
                (0x101300, 0x101301, 0x202100),
                (0x101800, 0x101810, 0x202100),
            ],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let steps = |steps: &[Step]| {
            let found = find(&pe, &[describe("_moved", trace(&["MovedText"], steps))]);
            found.values.get("_moved").copied()
        };
        // The text is used in the moved part, so the function is its first part.
        assert_eq!(steps(&[]), Some(0x101800));
        // Its calls are read in the moved part, in order.
        assert_eq!(steps(&[Step::FirstCallee(true)]), Some(0x101100));
        assert_eq!(steps(&[Step::CalleeNth(1)]), Some(0x101200));
        assert_eq!(steps(&[Step::LastCallee(true)]), Some(0x101300));
        // The jumps into its own parts are no branch to another function.
        assert_eq!(steps(&[Step::FirstBranch(true)]), Some(0x101100));
        // Its size is the bytes of both parts.
        let finder = bare_finder(&pe);
        assert_eq!(finder.size(0x101800), 0x10 + (moved_end - 0x101000));
        // A part its code does not jump to is not read.
        let mut later = Vec::new();
        finder
            .walk(0x101100, WALK_MOST, false, |op| {
                later.push(op.at);
                true
            })
            .unwrap();
        assert_eq!(later, vec![0x101100]);
        // The code after a call in the moved part is the call read after it, not the code at the
        // higher addresses of the first part.
        assert_eq!(
            finder.next_call_after(0x101800, 0x101007),
            Ok(Some(0x101200))
        );
    }

    #[test]
    fn nfr6_steps_follow_the_one_caller_the_source_describes() {
        // The traced body at 0x101000 has one caller, the helper at 0x101100, which a thin wrapper
        // at 0x101200 and a large function at 0x101300 both call.
        let mut large = caller(0x101300, 0x101100);
        large.resize(0x200, 0x90);
        let bytes = module(
            &[
                (0x101000, user(0x101000, 0x201000)),
                (0x101100, caller(0x101100, 0x101000)),
                (0x101200, caller(0x101200, 0x101100)),
                (0x101300, large),
                (0x201000, text("TabStripModel::ActivateTab")),
            ],
            &[
                (0x101000, 0x101008),
                (0x101100, 0x10110e),
                (0x101200, 0x10120e),
                (0x101300, 0x101500),
            ],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let how = trace(
            &["TabStripModel::ActivateTab"],
            &[Step::SoleCaller(3), Step::OnlyCallerAtMostBytes(0x80)],
        );
        let found = find(&pe, &[describe("tabs.activate_tab", how)]);
        // The helper has two callers, so the climb stops there, and only one caller is small.
        assert_eq!(found.values["tabs.activate_tab"], 0x101200);
        // With no size bound, two callers remain and nothing is taken.
        let how = trace(
            &["TabStripModel::ActivateTab"],
            &[Step::SoleCaller(3), Step::OnlyCallerAtMostBytes(0x1000)],
        );
        let found = find(&pe, &[describe("tabs.activate_tab", how)]);
        assert!(found.not_found["tabs.activate_tab"].starts_with("2 callers"));
        // The callee step reads the calls in order.
        let how = trace(
            &["TabStripModel::ActivateTab"],
            &[Step::SoleCaller(1), Step::CalleeNth(0)],
        );
        let found = find(&pe, &[describe("x", how)]);
        assert_eq!(found.values["x"], 0x101000);
    }

    #[test]
    fn nfr6_a_caller_is_taken_by_its_lead_only() {
        // The factory at 0x101000 uses the service name and has two callers: 0x101100, called
        // from ten places, and 0x101200, called from one.
        let mut parts = vec![
            (0x101000, user(0x101000, 0x201000)),
            (0x101100, caller(0x101100, 0x101000)),
            (0x101200, caller(0x101200, 0x101000)),
            (0x201000, text("AutocompleteClassifier")),
        ];
        let mut ranges = vec![
            (0x101000, 0x101008),
            (0x101100, 0x10110e),
            (0x101200, 0x10120e),
        ];
        for index in 0..11u32 {
            let at = 0x102000 + index * 0x20;
            let to = if index == 0 { 0x101200 } else { 0x101100 };
            parts.push((at, caller(at, to)));
            ranges.push((at, at + 14));
        }
        let bytes = module(&parts, &ranges);
        let pe = PeFile::parse(&bytes).unwrap();
        let lead = |times| {
            let how = trace(&["AutocompleteClassifier"], &[Step::MostCallersLead(times)]);
            find(&pe, &[describe("omnibox.classifier_for_profile", how)])
        };
        assert_eq!(lead(10).values["omnibox.classifier_for_profile"], 0x101100);
        assert!(lead(11).not_found["omnibox.classifier_for_profile"].starts_with("no caller leads"));
    }

    #[test]
    fn nfr6_the_function_most_code_calls_above_a_start_is_taken_by_its_lead() {
        // 0x101000 uses the text, and 0x101100 and 0x101200 each call it from one place. Above
        // them, 0x101300 calls 0x101100 and six helpers call 0x101300, while 0x101400 calls
        // 0x101200 and one helper calls 0x101400.
        let mut parts = vec![
            (0x101000, user(0x101000, 0x201000)),
            (0x101100, caller(0x101100, 0x101000)),
            (0x101200, caller(0x101200, 0x101000)),
            (0x101300, caller(0x101300, 0x101100)),
            (0x101400, caller(0x101400, 0x101200)),
            (0x201000, text("profile.example_pref")),
        ];
        let mut ranges = vec![
            (0x101000, 0x101008),
            (0x101100, 0x10110e),
            (0x101200, 0x10120e),
            (0x101300, 0x10130e),
            (0x101400, 0x10140e),
        ];
        for index in 0..7u32 {
            let at = 0x102000 + index * 0x20;
            let to = if index == 0 { 0x101400 } else { 0x101300 };
            parts.push((at, caller(at, to)));
            ranges.push((at, at + 14));
        }
        let bytes = module(&parts, &ranges);
        let pe = PeFile::parse(&bytes).unwrap();
        let above = |up: u32, lead: u32| How::MostCalledAbove {
            texts: vec!["profile.example_pref".into()],
            function: None,
            up,
            lead,
        };
        let value = |how: How| find(&pe, &[describe("x", how)]);
        // Two levels up, 0x101300 has six call sites against one.
        assert_eq!(value(above(2, 6)).values["x"], 0x101300);
        assert!(value(above(2, 7)).not_found["x"].starts_with("no function 2 levels up"));
        // One level up, both callers are called from one place, so neither leads.
        assert!(value(above(1, 2)).not_found["x"].starts_with("no function 1 levels up"));
        // The helpers at the top are called from nowhere, and nothing calls them.
        assert!(value(above(3, 2)).not_found["x"].starts_with("no function 3 levels up"));
        assert!(value(above(4, 2)).not_found["x"].starts_with("no function calls level 3"));
        // The start can be a function another value found.
        let found = find(
            &pe,
            &[
                describe("_start", trace(&["profile.example_pref"], &[])),
                describe(
                    "x",
                    How::MostCalledAbove {
                        texts: Vec::new(),
                        function: Some("_start".into()),
                        up: 2,
                        lead: 6,
                    },
                ),
            ],
        );
        assert_eq!(found.values["x"], 0x101300);
        // It starts from texts or from a function, not both and not neither.
        for (texts, function) in [
            (json!(["profile.example_pref"]), json!("_start")),
            (json!([]), json!(null)),
        ] {
            let text = json!({"schema": 1, "values": [
                {"path": "x", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "most_called_above",
                 "texts": texts, "function": function, "up": 1, "lead": 2}
            ]})
            .to_string();
            assert!(parse(&text).is_err(), "{texts} {function}");
        }
        let text = json!({"schema": 1, "values": [
            {"path": "x", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "most_called_above",
             "function": "_start", "up": 3, "lead": 3}
        ]})
        .to_string();
        let read = parse(&text).unwrap();
        assert_eq!(read[0].how.needs(), ["_start"]);
    }

    /// A finder over `pe` with no descriptions, to read class tables with.
    fn bare_finder<'p, 'a>(pe: &'p PeFile<'a>) -> Finder<'static, 'p, 'a> {
        Finder {
            pe,
            ranges: pe.function_ranges(),
            by_path: BTreeMap::new(),
            done: BTreeMap::new(),
            busy: BTreeSet::new(),
            cookie: pe.security_cookie(),
        }
    }

    /// `lea rax, [table]; mov [rcx], rax` at `from`: a class table written into an object.
    fn writes_table(from: u32, table_at: u32) -> Vec<u8> {
        let mut code = lea(from, 0, table_at);
        code.extend([0x48, 0x89, 0x01]);
        code
    }

    const BASE_TABLE: u32 = 0x201000;
    const SUB_TABLE: u32 = 0x201100;

    /// A class and a subclass that answers the same class name, as Edge's subclass of
    /// `ContentsWebView` does. The base's table at 0x201000 and the subclass's at 0x201100 hold
    /// another virtual in slot 0, the deleting destructor in slot 1 and the base's override at
    /// 0x101500, which calls the base class version at 0x101600, in slot 2. The base's constructor
    /// is at 0x101000, the subclass's at 0x101100, and 0x101800 makes one of each.
    fn shared_name_module() -> Vec<u8> {
        let mut base_constructor = writes_table(0x101000, BASE_TABLE);
        base_constructor.push(0xC3);
        let mut sub_constructor = call(0x101100, 0x101000);
        sub_constructor.extend(writes_table(0x101105, SUB_TABLE));
        sub_constructor.push(0xC3);
        let mut base_destructor = writes_table(0x101200, BASE_TABLE);
        base_destructor.push(0xC3);
        let mut base_deleting = call(0x101300, 0x101200);
        base_deleting.push(0xC3);
        let mut sub_deleting = writes_table(0x101400, SUB_TABLE);
        sub_deleting.extend(call(0x10140a, 0x101200));
        sub_deleting.push(0xC3);
        let mut maker = call(0x101800, 0x101100);
        maker.extend(call(0x101805, 0x101000));
        maker.push(0xC3);
        module(
            &[
                (0x101000, base_constructor),
                (0x101100, sub_constructor),
                (0x101200, base_destructor),
                (0x101300, base_deleting),
                (0x101400, sub_deleting),
                (0x101500, caller(0x101500, 0x101600)),
                (0x101600, vec![0xC3]),
                (0x101700, vec![0xC3]),
                (0x101800, maker),
                (BASE_TABLE, table(&[0x101700, 0x101300, 0x101500])),
                (SUB_TABLE, table(&[0x101700, 0x101400, 0x101500])),
            ],
            &[
                (0x101000, 0x10100b),
                (0x101100, 0x101110),
                (0x101200, 0x10120b),
                (0x101300, 0x101306),
                (0x101400, 0x101410),
                (0x101500, 0x10150e),
                (0x101600, 0x101601),
                (0x101700, 0x101701),
                (0x101800, 0x10180b),
            ],
        )
    }

    #[test]
    fn nfr6_a_class_gives_its_constructor_destructor_slot_and_override_from_its_tables() {
        let bytes = shared_name_module();
        let pe = PeFile::parse(&bytes).unwrap();
        let finder = bare_finder(&pe);
        let both = BTreeSet::from([BASE_TABLE, SUB_TABLE]);
        // The base constructor writes the base table and the subclass's constructor calls it.
        // The destructor the deleting destructors call writes it too, and is not a constructor.
        assert_eq!(finder.constructor_of(&both), Ok(0x101000));
        assert_eq!(finder.destructor_slot_of(&both), Ok(1));
        // Both tables hold the base's override, which calls the base class version.
        assert_eq!(finder.class_calling(&both, 0x101600), Ok(0x101500));
        // A name that gives the base's table alone gives the same answers.
        let base = BTreeSet::from([BASE_TABLE]);
        assert_eq!(finder.constructor_of(&base), Ok(0x101000));
        assert_eq!(finder.destructor_slot_of(&base), Ok(1));
        // Two functions of the tables call the base destructor, so it names no one function.
        assert!(finder
            .class_calling(&both, 0x101200)
            .unwrap_err()
            .starts_with("2 functions"));
        // A function no table function calls gives none.
        assert!(finder
            .class_calling(&both, 0x101700)
            .unwrap_err()
            .starts_with("no functions"));
    }

    #[test]
    fn nfr6_two_constructors_that_do_not_call_each_other_give_no_constructor() {
        let mut bytes = shared_name_module();
        // The subclass's constructor no longer calls the base's: its call becomes five nops.
        let at = 0x400 + (0x101100 - 0x100000);
        assert_eq!(bytes[at], 0xE8);
        bytes[at..at + 5].fill(0x90);
        let pe = PeFile::parse(&bytes).unwrap();
        let finder = bare_finder(&pe);
        let both = BTreeSet::from([BASE_TABLE, SUB_TABLE]);
        assert!(finder
            .constructor_of(&both)
            .unwrap_err()
            .starts_with("no constructors"));
    }

    #[test]
    fn nfr6_the_class_kinds_read_their_names_and_the_value_they_call() {
        let text = json!({"schema": 1, "values": [
            {"path": "a.set", "source": ["x.h"], "tag": "1.2.3.4", "kind": "class_calling",
             "names": ["ContentsWebView"], "calls": "_base_set"},
            {"path": "a.make", "source": ["x.h"], "tag": "1.2.3.4", "kind": "class_constructor",
             "names": ["ContentsWebView"]},
            {"path": "a.slot", "source": ["x.h"], "tag": "1.2.3.4",
             "kind": "class_destructor_slot", "names": ["ContentsWebView"], "part": "view"}
        ]})
        .to_string();
        let all = parse(&text).unwrap();
        assert_eq!(
            all[0].how,
            How::ClassCalling {
                names: vec!["ContentsWebView".into()],
                part: Part::Object,
                calls: "_base_set".into(),
            }
        );
        assert_eq!(all[0].how.needs(), ["_base_set"]);
        assert!(all[1].how.needs().is_empty());
        assert_eq!(
            all[2].how,
            How::ClassDestructorSlot {
                names: vec!["ContentsWebView".into()],
                part: Part::View,
            }
        );
        let nameless = json!({"schema": 1, "values": [
            {"path": "a", "source": ["x.h"], "tag": "1.2.3.4", "kind": "class_constructor",
             "names": []}
        ]})
        .to_string();
        assert!(parse(&nameless)
            .unwrap_err()
            .contains("nothing to look for"));
        // A module without the class names gives no tables, so nothing is taken.
        let bytes = shared_name_module();
        let pe = PeFile::parse(&bytes).unwrap();
        let found = find(&pe, &all);
        assert_eq!(found.not_found["a.make"], "no class tables");
        assert_eq!(found.not_found["a.slot"], "no class tables");
        assert!(found.not_found["a.set"].starts_with("needs _base_set"));
    }

    fn holders(
        texts: &[&str],
        also: &[&str],
        named_static: Option<u32>,
        outside_tables: bool,
        smallest_lead: Option<u32>,
    ) -> How {
        How::Trace {
            texts: texts.iter().map(|text| (*text).to_owned()).collect(),
            also: also.iter().map(|text| (*text).to_owned()).collect(),
            named_static,
            outside_tables,
            smallest_lead,
            steps: Vec::new(),
        }
    }

    #[test]
    fn nfr6_a_second_text_leaves_the_function_that_uses_both() {
        // chrome::NewTab at 0x101000 uses the action and the histogram. The tab strip's menu at
        // 0x101100 uses only the histogram, and 0x101200 only the action.
        let mut both = lea(0x101000, 1, 0x201000);
        both.extend(lea(0x101007, 2, 0x201100));
        both.push(0xC3);
        let bytes = module(
            &[
                (0x101000, both),
                (0x101100, user(0x101100, 0x201100)),
                (0x101200, user(0x101200, 0x201000)),
                (0x201000, text("NewTab")),
                (0x201100, text("Tab.NewTab")),
            ],
            &[
                (0x101000, 0x10100f),
                (0x101100, 0x101108),
                (0x101200, 0x101208),
            ],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let how = holders(&["NewTab"], &["Tab.NewTab"], None, false, None);
        let found = find(&pe, &[describe("tabs.new_tab", how)]);
        assert_eq!(found.values["tabs.new_tab"], 0x101000);
        // The action alone has two users, so it gives nothing.
        let found = find(&pe, &[describe("tabs.new_tab", trace(&["NewTab"], &[]))]);
        assert!(found.not_found["tabs.new_tab"].starts_with("2 functions"));
        // A second text the build does not hold gives nothing.
        let how = holders(&["NewTab"], &["Tab.Other"], None, false, None);
        let found = find(&pe, &[describe("tabs.new_tab", how)]);
        assert!(found.not_found["tabs.new_tab"].contains("none of the texts"));
    }

    #[test]
    fn nfr6_a_named_static_is_followed_to_the_smallest_function_outside_the_tables() {
        // The key at 0x202000 keeps its default value, then a pointer to its name. The lookup at
        // 0x101000 (16 bytes), a larger function at 0x101100 (64 bytes) and an override at
        // 0x101400 (8 bytes), which the class table at 0x203000 holds, all use the key.
        let mut key = vec![0u8; 8];
        key.extend(table(&[0x201000]));
        let bytes = module(
            &[
                (0x101000, user(0x101000, 0x202000)),
                (0x101100, user(0x101100, 0x202000)),
                (0x101400, user(0x101400, 0x202000)),
                (0x201000, text("kContentWindowForRootWindow")),
                (0x201100, text("kOther")),
                (0x202000, key),
                (0x203000, table(&[0x101400])),
            ],
            &[
                (0x101000, 0x101010),
                (0x101100, 0x101140),
                (0x101400, 0x101408),
            ],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let name = ["kContentWindowForRootWindow"];
        let path = "navigation.content_window_for_hwnd";
        let run = |how| find(&pe, &[describe(path, how)]);
        let reason = |how| run(how).not_found[path].clone();
        assert_eq!(
            run(holders(&name, &[], Some(8), true, Some(2))).values[path],
            0x101000
        );
        // Without leaving out the override, the smallest is the override.
        assert_eq!(
            run(holders(&name, &[], Some(8), false, Some(2))).values[path],
            0x101400
        );
        // A lead the sizes do not show gives nothing.
        assert!(reason(holders(&name, &[], Some(8), true, Some(5))).contains("5 times smaller"));
        // Without a size rule two functions are left.
        assert!(reason(holders(&name, &[], Some(8), true, None)).starts_with("2 functions"));
        // The text itself is used by no code, only named by the key.
        assert!(reason(holders(&name, &[], None, false, None)).starts_with("no functions"));
        // A name no static points at gives nothing.
        assert!(reason(holders(&["kOther"], &[], Some(8), false, None)).contains("no static"));
    }

    #[test]
    fn nfr6_the_user_of_a_key_that_most_tables_hold_is_the_inherited_virtual() {
        // The key at 0x202000 names "kInternalPaddingKey". The base class's virtual at 0x101000,
        // which six subclass tables inherit, an override at 0x101100 that two hold and a
        // constructor at 0x101200 that none holds all use it. So does code at 0x101800 that the
        // exception table does not list, which ten words hold.
        let mut key = vec![0u8; 8];
        key.extend(table(&[0x201000]));
        let bytes = module(
            &[
                (0x101000, user(0x101000, 0x202000)),
                (0x101100, user(0x101100, 0x202000)),
                (0x101200, user(0x101200, 0x202000)),
                (0x101800, user(0x101800, 0x202000)),
                (0x201000, text("kInternalPaddingKey")),
                (0x202000, key),
                (0x203000, table(&[0x101000; 6])),
                (0x203100, table(&[0x101100; 2])),
                (0x203200, table(&[0x101800; 10])),
            ],
            &[
                (0x101000, 0x101008),
                (0x101100, 0x101108),
                (0x101200, 0x101208),
            ],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let path = "bubble_anchor";
        let run = |named_static, lead| {
            let how = How::MostHeld {
                texts: vec!["kInternalPaddingKey".into()],
                named_static,
                lead,
            };
            find(&pe, &[describe(path, how)])
        };
        // Six against two, and the unlisted code is left out.
        assert_eq!(run(Some(8), 3).values[path], 0x101000);
        // A lead the tables do not show gives nothing.
        assert!(run(Some(8), 4).not_found[path].contains("4 times as often"));
        // The text itself is used by no code, only named by the key.
        assert!(run(None, 3).not_found[path].contains("no listed function"));
        // A lead of zero is refused with the file.
        let zero = json!({"schema": 1, "values": [{"path": "p", "source": ["x.cc"],
            "tag": "1.2.3.4", "kind": "most_held", "texts": ["A"], "lead": 0}]});
        assert!(parse(&zero.to_string()).unwrap_err().contains("nothing"));
    }

    #[test]
    fn nfr6_a_slot_found_in_one_table_reads_the_same_slot_of_another() {
        // The frame view's OnPaint at 0x101020 is slot 2 of its table at 0x203000. The corner's
        // table at 0x203100 starts with 0x101040, which only it holds, and keeps its own OnPaint,
        // 0x101030, in slot 2.
        let frame: [u32; 3] = [0x101000, 0x101010, 0x101020];
        let corner: [u32; 3] = [0x101040, 0x101010, 0x101030];
        let mut parts = vec![
            (0x101020, user(0x101020, 0x201000)),
            (0x101040, user(0x101040, 0x201100)),
            (0x201000, text("BrowserFrameViewWin::OnPaint")),
            (0x201100, text("CustomFloatingCorner")),
            (0x203000, table(&frame)),
            (0x203100, table(&corner)),
        ];
        let mut ranges = vec![(0x101020, 0x101028), (0x101040, 0x101048)];
        for function in [0x101000, 0x101010, 0x101030] {
            parts.push((function, vec![0xC3]));
            ranges.push((function, function + 1));
        }
        let bytes = module(&parts, &ranges);
        let pe = PeFile::parse(&bytes).unwrap();
        let descriptions = [
            describe(
                "layout.on_paint",
                trace(&["BrowserFrameViewWin::OnPaint"], &[]),
            ),
            describe(
                "layout.frame_vtable",
                How::TableOf {
                    function: "layout.on_paint".into(),
                    slot: 2,
                },
            ),
            describe("_corner_first", trace(&["CustomFloatingCorner"], &[])),
            describe(
                "layout.corner_vtable",
                How::TableOf {
                    function: "_corner_first".into(),
                    slot: 0,
                },
            ),
            describe(
                "layout.on_paint_slot",
                How::SlotOf {
                    table: "layout.frame_vtable".into(),
                    function: "layout.on_paint".into(),
                },
            ),
            describe(
                "layout.corner_paint",
                How::SlotIn {
                    table: "layout.corner_vtable".into(),
                    slot: "layout.on_paint_slot".into(),
                },
            ),
            describe(
                "x",
                How::SlotIn {
                    table: "layout.corner_vtable".into(),
                    slot: "layout.missing_slot".into(),
                },
            ),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["layout.on_paint_slot"], 2);
        assert_eq!(found.values["layout.corner_paint"], 0x101030);
        assert_eq!(
            found.not_found["x"],
            "needs layout.missing_slot, which has no description"
        );
    }

    #[test]
    fn nfr6_a_slot_is_the_one_every_table_that_holds_the_function_holds_it_in() {
        // View::OnPaint at 0x101020 is slot 2 of the class tables at 0x203000 and 0x203100, which
        // the constructors at 0x101100 and 0x101110 load. A stray word at 0x204008 holds it too,
        // with no table above it.
        let build = |more: Vec<(u32, Vec<u8>)>| {
            let mut parts = vec![
                (0x101020, user(0x101020, 0x201000)),
                (0x101100, user(0x101100, 0x203000)),
                (0x101110, user(0x101110, 0x203100)),
                (0x201000, text("View::OnPaint")),
                (0x203000, table(&[0x101000, 0x101010, 0x101020])),
                (0x203100, table(&[0x101040, 0x101010, 0x101020, 0x101030])),
                (0x204008, table(&[0x101020])),
            ];
            parts.extend(more);
            let mut ranges = vec![(0x101020, 0x101028)];
            for constructor in [0x101100, 0x101110, 0x101120] {
                ranges.push((constructor, constructor + 8));
            }
            for function in [0x101000, 0x101010, 0x101030, 0x101040, 0x101050] {
                parts.push((function, vec![0xC3]));
                ranges.push((function, function + 1));
            }
            module(&parts, &ranges)
        };
        let file = json!({"schema": 1, "values": [
            {"path": "_view_on_paint", "source": ["view.cc"], "tag": "1.2.3.4", "kind": "trace",
             "texts": ["View::OnPaint"]},
            {"path": "layout.on_paint_slot", "source": ["view.h"], "tag": "1.2.3.4",
             "kind": "slot_held", "function": "_view_on_paint"}
        ]})
        .to_string();
        let descriptions = parse(&file).unwrap();
        assert_eq!(
            descriptions[1].how,
            How::SlotHeld {
                function: "_view_on_paint".into()
            }
        );
        assert_eq!(descriptions[1].how.needs(), ["_view_on_paint"]);
        let bytes = build(vec![]);
        let found = find(&PeFile::parse(&bytes).unwrap(), &descriptions);
        assert_eq!(found.values["layout.on_paint_slot"], 2);
        // A subclass's table that keeps the function where its base does changes nothing, but a
        // table that holds it in another slot leaves no one slot.
        let bytes = build(vec![
            (0x101120, user(0x101120, 0x203200)),
            (0x203200, table(&[0x101050, 0x101020])),
        ]);
        let found = find(&PeFile::parse(&bytes).unwrap(), &descriptions);
        assert_eq!(
            found.not_found["layout.on_paint_slot"],
            "2 slots the class tables hold it in: 0x1, 0x2"
        );
        // A table no code loads that follows another one is counted from that one's start, so
        // its slot does not agree and nothing is taken.
        let bytes = build(vec![(0x203018, table(&[0x101050, 0x101010, 0x101020]))]);
        let found = find(&PeFile::parse(&bytes).unwrap(), &descriptions);
        assert_eq!(
            found.not_found["layout.on_paint_slot"],
            "2 slots the class tables hold it in: 0x2, 0x5"
        );
        // A function no table holds has no slot.
        let bytes = module(
            &[
                (0x101020, user(0x101020, 0x201000)),
                (0x201000, text("View::OnPaint")),
            ],
            &[(0x101020, 0x101028)],
        );
        let found = find(&PeFile::parse(&bytes).unwrap(), &descriptions);
        assert_eq!(
            found.not_found["layout.on_paint_slot"],
            "no slots the class tables hold it in"
        );
    }

    #[test]
    fn nfr6_a_slot_from_a_public_header_reads_the_table_the_found_function_is_in() {
        // OpenURL is slot 1 of the table at 0x203000. Slot 7 and slot 13 are other functions.
        let functions: Vec<u32> = (0..16).map(|slot| 0x101000 + slot * 0x10).collect();
        let mut parts = vec![
            (0x101010, user(0x101010, 0x201000)),
            (0x201000, text("WebContentsImpl::OpenURL")),
            (0x203000, table(&functions)),
        ];
        let mut ranges = vec![(0x101010, 0x101018)];
        for function in functions.iter().filter(|function| **function != 0x101010) {
            parts.push((*function, vec![0xC3]));
            ranges.push((*function, function + 1));
        }
        let bytes = module(&parts, &ranges);
        let pe = PeFile::parse(&bytes).unwrap();
        let descriptions = [
            describe(
                "navigation.open_url",
                trace(&["WebContentsImpl::OpenURL"], &[]),
            ),
            describe(
                "_web_contents_table",
                How::TableOf {
                    function: "navigation.open_url".into(),
                    slot: 1,
                },
            ),
            describe(
                "tabs.visible_url",
                How::TableSlot {
                    table: "_web_contents_table".into(),
                    slot: 13,
                },
            ),
            describe(
                "_open_url_slot",
                How::SlotOf {
                    table: "_web_contents_table".into(),
                    function: "navigation.open_url".into(),
                },
            ),
            describe(
                "omnibox.browser_context",
                How::TableSlot {
                    table: "_web_contents_table".into(),
                    slot: 40,
                },
            ),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["_web_contents_table"], 0x203000);
        assert_eq!(found.values["tabs.visible_url"], 0x1010d0);
        assert_eq!(found.values["_open_url_slot"], 1);
        // A slot past the table's end is not read as a function.
        assert!(found.not_found["omnibox.browser_context"].contains("past its end"));
        // Steps are not row values.
        assert!(found.row_values().all(|(path, _)| !path.starts_with('_')));
    }

    #[test]
    fn nfr6_a_value_whose_input_is_not_found_is_not_found() {
        let bytes = module(&[(0x101000, vec![0xC3])], &[(0x101000, 0x101001)]);
        let pe = PeFile::parse(&bytes).unwrap();
        let descriptions = [
            describe("navigation.active_web_contents", trace(&["Missing"], &[])),
            describe(
                "side_panel.browser_offset",
                How::FirstLoad {
                    function: "navigation.active_web_contents".into(),
                },
            ),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(
            found.not_found["side_panel.browser_offset"],
            "needs navigation.active_web_contents, which was not found"
        );
    }

    #[test]
    fn nfr6_a_member_offset_is_read_from_the_accessor_the_finder_found() {
        // mov rax, [rcx + 0x558]; ret, which uses the text through a later lea.
        let mut accessor = vec![0x48, 0x8B, 0x81, 0x58, 0x05, 0x00, 0x00];
        accessor.extend(lea(0x101007, 2, 0x201000));
        accessor.push(0xC3);
        let bytes = module(
            &[
                (0x101000, accessor),
                (0x201000, text("Browser::GetActiveWebContents")),
            ],
            &[(0x101000, 0x10100f)],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let descriptions = [
            describe(
                "tabs.active_web_contents",
                trace(&["Browser::GetActiveWebContents"], &[]),
            ),
            describe(
                "tabs.browser_in_view",
                How::FirstLoad {
                    function: "tabs.active_web_contents".into(),
                },
            ),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["tabs.browser_in_view"], 0x558);
    }

    /// How `View::SetBoundsRect` starts on Chromium 156 and Edge 157: it copies the argument to
    /// r14 and `this` to rsi, compares the origins of the new rect and `bounds_` at 0x1c8, then
    /// their sizes, overwriting rcx and rdx on the way.
    const SET_BOUNDS_START: &[u8] = &[
        0x41, 0x57, // push r15
        0x56, // push rsi
        0x48, 0x83, 0xEC, 0x28, // sub rsp, 0x28
        0x49, 0x89, 0xD6, // mov r14, rdx
        0x48, 0x89, 0xCE, // mov rsi, rcx
        0xF3, 0x0F, 0x7E, 0x02, // movq xmm0, [rdx]
        0xF3, 0x0F, 0x7E, 0x89, 0xC8, 0x01, 0x00, 0x00, // movq xmm1, [rcx + 0x1c8]
        0x66, 0x0F, 0x76, 0xC8, // pcmpeqd xmm1, xmm0
        0x66, 0x0F, 0x70, 0xC1, 0x50, // pshufd xmm0, xmm1, 0x50
        0x66, 0x0F, 0x50, 0xC0, // movmskpd eax, xmm0
        0x83, 0xF8, 0x03, // cmp eax, 3
        0x75, 0x20, // jne
        0x41, 0x8B, 0x46, 0x08, // mov eax, [r14 + 8]
        0x41, 0x8B, 0x4E, 0x0C, // mov ecx, [r14 + 0xc]
        0x8B, 0x96, 0xD0, 0x01, 0x00, 0x00, // mov edx, [rsi + 0x1d0]
        0x44, 0x8B, 0x86, 0xD4, 0x01, 0x00, 0x00, // mov r8d, [rsi + 0x1d4]
        0x39, 0xD0, // cmp eax, edx
    ];
    /// `add rsp, 0x28; pop rsi; pop r15; ret`.
    const SET_BOUNDS_END: &[u8] = &[0x48, 0x83, 0xC4, 0x28, 0x5E, 0x41, 0x5F, 0xC3];

    /// A function at `at` that starts with `start`, then uses the text at `text_at`, then returns.
    fn rect_function(at: u32, start: &[u8], text_at: u32) -> Vec<u8> {
        let mut bytes = start.to_vec();
        bytes.extend(lea(at + start.len() as u32, 1, text_at));
        bytes.extend_from_slice(SET_BOUNDS_END);
        bytes
    }

    #[test]
    fn nfr6_a_views_bounds_offset_is_read_where_set_bounds_rect_compares_the_rects() {
        let (at, text_at) = (0x101000, 0x201000);
        let bytes = listed(
            vec![(at, rect_function(at, SET_BOUNDS_START, text_at))],
            vec![(text_at, text("View::Layout(set_bounds)"))],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let read = parse(
            &json!({"schema": 1, "values": [
                {"path": "app_window.set_bounds", "source": ["ui/views/view.cc"],
                 "tag": "156.0.8078.80", "kind": "trace", "texts": ["View::Layout(set_bounds)"],
                 "steps": [{"sole_caller": 3}]},
                {"path": "layout.view_bounds_offset", "source": ["ui/views/view.cc"],
                 "tag": "156.0.8078.80", "kind": "rect_member",
                 "function": "app_window.set_bounds"}
            ]})
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            read[1].how,
            How::RectMember {
                function: "app_window.set_bounds".into()
            }
        );
        assert_eq!(read[1].how.needs(), ["app_window.set_bounds"]);
        let found = find(&pe, &read);
        assert_eq!(found.values["app_window.set_bounds"], u64::from(at));
        assert_eq!(found.values["layout.view_bounds_offset"], 0x1C8);
    }

    #[test]
    fn nfr6_a_views_bounds_offset_is_refused_unless_the_loads_compare_two_rects() {
        // `mov eax, [rcx + 0x10]` first: the first member read is no rect.
        let other_first = [&[0x8B, 0x41, 0x10][..], SET_BOUNDS_START].concat();
        // `movups xmm1, [rcx + 0x1c8]` alone: nothing is compared with it.
        let no_argument: [u8; 7] = [0x0F, 0x10, 0x89, 0xC8, 0x01, 0x00, 0x00];
        // `mov rcx, [rip]` first: rcx no longer holds `this`.
        let overwritten = [&[0x48, 0x8B, 0x0D, 0, 0, 0, 0][..], SET_BOUNDS_START].concat();
        let cases: [(&str, &[u8], &str); 3] = [
            ("One", &other_first, "from 0x10 do not cover a rect"),
            ("Two", &no_argument, "the argument do not cover a rect"),
            ("Three", &overwritten, "reads no member of this"),
        ];
        let mut functions = Vec::new();
        let mut data = Vec::new();
        let mut descriptions = Vec::new();
        for (index, (name, start, _)) in cases.iter().enumerate() {
            let at = 0x101000 + 0x400 * index as u32;
            let text_at = 0x201000 + 0x100 * index as u32;
            functions.push((at, rect_function(at, start, text_at)));
            data.push((text_at, text(name)));
            descriptions.push(describe(&format!("_{name}"), trace(&[*name], &[])));
            descriptions.push(describe(
                &format!("rect.{name}"),
                How::RectMember {
                    function: format!("_{name}"),
                },
            ));
        }
        let bytes = listed(functions, data);
        let pe = PeFile::parse(&bytes).unwrap();
        let found = find(&pe, &descriptions);
        for (name, _, reason) in cases {
            assert!(found.values.contains_key(&format!("_{name}")), "{name}");
            let why = &found.not_found[&format!("rect.{name}")];
            assert!(why.contains(reason), "{name}: {why}");
        }
    }

    #[test]
    fn nfr6_a_report_keeps_values_the_runtime_reads_itself_apart() {
        let found = Found {
            values: BTreeMap::new(),
            not_found: BTreeMap::from([
                ("tabs.get_tab_model".to_owned(), "no description".to_owned()),
                (
                    "navigation.open_url_params".to_owned(),
                    "no description".to_owned(),
                ),
            ]),
        };
        let window = &report(&found)["window"];
        assert_eq!(window.left_out, ["tabs.get_tab_model: no description"]);
        assert_eq!(
            window.not_found,
            ["navigation.open_url_params: no description"]
        );
    }

    #[test]
    fn nfr6_a_value_the_runtime_finds_or_does_not_read_is_left_out_of_the_score() {
        let found = Found {
            values: BTreeMap::from([("toolbar.get_widget_slot".to_owned(), 0xc)]),
            not_found: BTreeMap::new(),
        };
        let verified = json!({
            "frame": {},
            "build": {
                "layout": {"frame_browser_window_offset": "0x340"},
                "toolbar": {"get_widget_slot": "0xb"},
                "tabs": {
                    "tab_at": "0x458950",
                    "tab_collection": "0x30",
                    "close_tab": "0x9fb4c90",
                    "tab_count": "0x3481560",
                },
            }
        });
        let score = score(&found, &verified);
        let window = &score.groups[WINDOW];
        // A reflected value that was found is still checked.
        assert_eq!(
            window.wrong,
            ["toolbar.get_widget_slot: found 0xc, verified 0xb"]
        );
        assert_eq!(
            window.not_found,
            [
                "tabs.close_tab: no description",
                "tabs.tab_at: no description"
            ]
        );
        assert_eq!(
            window.left_out,
            [
                "layout.frame_browser_window_offset: the runtime finds it in the browser's memory",
                "tabs.tab_collection: unused, the build has its own GetWebContentsAt",
                "tabs.tab_count: the runtime counts the tabs where GetWebContentsAt first answers null"
            ]
        );
    }

    /// The values of a verified Chrome 156 row that open addresses, with an undescribed one.
    fn opening_row() -> Value {
        json!({
            "frame": {"client_view_slot": "0x9e", "version": "156.0.8078.80"},
            "build": {
                "version": [156, 0, 8078, 80],
                "layout": {"frame_ids": [7, 8], "frame_browser_window_offset": "0x340"},
                "navigation": {
                    "open_url": "0x81c7b80",
                    "open_url_params": "0x6ff88b0",
                    "open_url_params_drop": "0x2144a80",
                    "signatures": [["0x6ff88b0", "4156"]],
                },
                "side_panel": {"toggle": "0x970e610"},
                "tabs": {
                    "tab_at": "0x458950",
                    "tab_collection": "0x30",
                    "tab_count": "0x3481560",
                    "tab_object": "0x7fff0000",
                    "new_tab_delay_ms": 0,
                },
            }
        })
    }

    #[test]
    fn nfr6_a_report_names_every_row_value_that_has_no_description() {
        let found = Found {
            values: BTreeMap::from([
                ("tabs.tab_at".to_owned(), 0x458950),
                ("navigation.open_url".to_owned(), 0x81c7b80),
            ]),
            not_found: BTreeMap::from([(
                "side_panel.toggle".to_owned(),
                "2 functions that use the text".to_owned(),
            )]),
        };
        let found = with_undescribed(found, &[opening_row()]);
        let groups = report(&found);
        let window = &groups[WINDOW];
        assert_eq!(
            window.not_found,
            [
                "frame.client_view_slot: no description",
                "navigation.open_url_params: no description",
                "navigation.open_url_params_drop: no description"
            ]
        );
        // Values the runtime finds itself are listed apart, and an unused one not at all.
        assert_eq!(
            window.left_out,
            [
                "layout.frame_browser_window_offset: no description",
                "tabs.tab_count: no description"
            ]
        );
        assert!(!found.not_found.contains_key("tabs.tab_collection"));
        // A list is named once, in its feature, and a reason the finder gave is kept.
        assert_eq!(
            groups["frame colour"].not_found,
            ["layout.frame_ids: no description"]
        );
        assert_eq!(
            groups["sidebar"].not_found,
            ["side_panel.toggle: 2 functions that use the text"]
        );
        // Found values, versions, signatures and the absent address are not listed.
        assert_eq!(found.values.len(), 2);
        assert!(found
            .not_found
            .keys()
            .all(|path| !path.starts_with("version")
                && !path.contains("signatures")
                && path != "tabs.tab_object"
                && path != "tabs.new_tab_delay_ms"));
    }

    #[test]
    fn nfr6_open_url_params_stop_no_row_once_its_own_ways_to_open_are_found() {
        let own = [
            ("navigation.get_controller", 0x81ba2e0),
            ("navigation.load_url", 0xcd5330),
            ("navigation.add_tab_at", 0xbaab620),
        ];
        let found = Found {
            values: own
                .iter()
                .map(|(path, value)| ((*path).to_owned(), *value))
                .collect(),
            not_found: BTreeMap::new(),
        };
        let found = with_undescribed(found, &[opening_row()]);
        let window = &report(&found)[WINDOW];
        assert!(window
            .not_found
            .iter()
            .all(|line| !line.starts_with("navigation.open_url_")));
        assert!(window
            .left_out
            .contains(&"navigation.open_url_params: no description".to_owned()));
        let score = score(&found, &opening_row());
        assert!(score.groups[WINDOW]
            .left_out
            .contains(&"navigation.open_url_params: the runtime opens addresses through GetController, LoadURL and AddAndReturnTabAt".to_owned()));
        // The three are new values that no verified row holds yet.
        assert_eq!(score.groups[WINDOW].unchecked.len(), 3);
    }

    #[test]
    fn fr12_every_value_of_the_suggestions_part_is_described() {
        let all = descriptions().unwrap();
        let fields: Vec<&str> = crate::row_make::FIELDS
            .iter()
            .map(|field| field.path)
            .filter(|path| path.starts_with("suggest."))
            .collect();
        assert_eq!(fields.len(), 15);
        for path in fields {
            assert!(all.iter().any(|each| each.path == path), "{path}");
        }
    }

    #[test]
    fn nfr6_the_ways_to_open_an_address_are_described_and_the_checked_in_rows_are_read() {
        let all = descriptions().unwrap();
        for path in [
            "navigation.get_controller",
            "navigation.load_url",
            "navigation.add_tab_at",
        ] {
            assert!(all.iter().any(|each| each.path == path), "{path}");
        }
        let rows = checked_in_rows();
        assert!(!rows.is_empty());
        assert!(rows
            .iter()
            .all(|row| row["frame"].is_object() && row["build"].is_object()));
    }

    #[test]
    fn nfr6_the_frame_table_and_hwnd_for_view_do_not_stop_a_row() {
        // The runtime reads the frame view's class table from the live frame view and tells a
        // view's window by its widget, so a build where they are not found keeps its row.
        let found = Found {
            values: BTreeMap::from([("frame.client_view_bounds".to_owned(), 0x101050)]),
            not_found: BTreeMap::from([(
                "layout.frame_vtable".to_owned(),
                "3 class tables: 0x1000, 0x2000, 0x3000".to_owned(),
            )]),
        };
        let verified = json!({
            "frame": {
                "frame_view_vtable": 0x3000u64,
                "client_view_bounds": 0x101050u64,
                "hwnd_for_view": 0x2b70u64,
                "hwnd_for_view_prologue": "4883ec28",
            },
            "build": {"layout": {"frame_vtable": "0x3000"}},
        });
        let window = &score(&found, &verified).groups[WINDOW];
        assert_eq!(window.hit, 1);
        assert!(window.not_found.is_empty(), "{:?}", window.not_found);
        assert_eq!(
            window.left_out,
            [
                "frame.frame_view_vtable: the runtime finds it in the browser's memory",
                "frame.hwnd_for_view: the runtime finds it in the browser's memory",
                "layout.frame_vtable: the runtime finds it in the browser's memory"
            ]
        );
    }

    #[test]
    fn nfr6_the_finder_is_scored_value_by_value_against_a_verified_row() {
        let found = Found {
            values: BTreeMap::from([
                ("navigation.open_url".to_owned(), 0x81c7b80),
                ("omnibox.classify".to_owned(), 0x63cd11),
                ("frame.frame_view_vtable".to_owned(), 0xfce1070),
                ("layout.layout".to_owned(), 0x1234),
                ("_web_contents_table".to_owned(), 0x5000),
            ]),
            not_found: BTreeMap::from([(
                "side_panel.toggle".to_owned(),
                "2 functions that use the text".to_owned(),
            )]),
        };
        let verified = json!({
            "frame": {"frame_view_vtable": 265162864u64, "version": "156.0.8078.81"},
            "build": {
                "version": [156, 0, 8078, 81],
                "navigation": {"open_url": "0x81c7b80", "signatures": [["0x81c7b80", "4157"]]},
                "omnibox": {"classify": "0x63cd10"},
                "side_panel": {"toggle": "0x970e610", "features_offset": "0xd0"},
                "tabs": {"new_tab_delay_ms": 0, "tab_object": "0x7fff0000"},
            }
        });
        let score = score(&found, &verified);
        assert_eq!(score.wrong(), 1);
        assert_eq!(score.groups[WINDOW].hit, 2);
        assert_eq!(
            score.groups["address bar functions"].wrong,
            ["omnibox.classify: found 0x63cd11, verified 0x63cd10"]
        );
        assert_eq!(
            score.groups["sidebar"].not_found,
            [
                "side_panel.features_offset: no description",
                "side_panel.toggle: 2 functions that use the text"
            ]
        );
        assert_eq!(score.groups[WINDOW].unchecked, ["layout.layout: 0x1234"]);
        assert!(score.groups.values().all(|group| group.left_out.is_empty()));
        let groups = report(&found);
        assert_eq!(groups["sidebar"].not_found.len(), 1);
        assert!(groups
            .values()
            .all(|group| group.found.iter().all(|line| !line.starts_with('_'))));
    }

    #[test]
    fn nfr6_page_info_is_scored_against_the_function_an_older_row_keeps_with_the_address_bar() {
        let verified = json!({"frame": {}, "build": {"omnibox": {"show_page_info": "0x9d662f0"}}});
        let found = |at: u64| Found {
            values: BTreeMap::from([("page_info.show_dialog".to_owned(), at)]),
            not_found: BTreeMap::new(),
        };
        let right = score(&found(0x9d662f0), &verified);
        assert_eq!(right.groups["security chip"].hit, 1);
        assert_eq!(right.wrong(), 0);
        let wrong = score(&found(0x9d662f1), &verified);
        assert_eq!(wrong.groups["security chip"].wrong.len(), 1);
        // A row with a page info part of its own is scored by that part alone.
        let own = json!({"frame": {}, "build": {
            "omnibox": {"show_page_info": "0x9d662f1"},
            "page_info": {"show_dialog": ["0x9d662f0", "4157"]},
        }});
        assert!(!verified_values(&own).contains_key("page_info.show_dialog"));
    }

    /// A piece of code, placed where the pieces before it end.
    enum Piece {
        Raw(&'static [u8]),
        Call(u32),
        /// `lea rcx, [rip + to]`.
        Lea(u32),
        /// `call [rip + to]`, as a call through Control Flow Guard's pointer.
        CallPointer(u32),
    }

    const RET: Piece = Piece::Raw(&[0xC3]);
    /// `mov rax, [rax]`: the object's table.
    const LOAD_TABLE: Piece = Piece::Raw(&[0x48, 0x8B, 0x00]);

    fn code(at: u32, pieces: &[Piece]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for piece in pieces {
            let here = at + bytes.len() as u32;
            match piece {
                Piece::Raw(raw) => bytes.extend_from_slice(raw),
                Piece::Call(to) => bytes.extend(call(here, *to)),
                Piece::Lea(to) => bytes.extend(lea(here, 1, *to)),
                Piece::CallPointer(to) => {
                    bytes.extend([0xFF, 0x15]);
                    bytes.extend(((i64::from(*to) - i64::from(here) - 6) as i32).to_le_bytes());
                }
            }
        }
        bytes
    }

    /// A module of the functions, each listed in the exception table to its last byte, and data.
    fn listed(functions: Vec<(u32, Vec<u8>)>, data: Vec<(u32, Vec<u8>)>) -> Vec<u8> {
        let ranges: Vec<(u32, u32)> = functions
            .iter()
            .map(|(at, code)| (*at, at + code.len() as u32))
            .collect();
        let mut parts = functions;
        parts.extend(data);
        module(&parts, &ranges)
    }

    fn from(function: &str, steps: Vec<Step>) -> How {
        How::From {
            function: function.into(),
            steps,
        }
    }

    #[test]
    fn nfr6_the_kinds_that_follow_calls_and_slots_are_read_from_json() {
        let text = json!({"schema": 1, "values": [
            {"path": "a", "source": ["x.h"], "tag": "1.2.3.4", "kind": "slot_add",
             "slot": "b", "add": -6},
            {"path": "c", "source": ["x.h"], "tag": "1.2.3.4", "kind": "slot_with",
             "function": "d", "at": "e", "slot": "a"},
            {"path": "f", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "linked",
             "calls": "g", "only_call": true, "virtual_slots": [3], "called_by": "h"},
            {"path": "i", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "linked",
             "calls": "g", "called_by_texts": ["Action"]},
            {"path": "j", "source": ["x.h"], "tag": "1.2.3.4", "kind": "called_with",
             "texts": ["about:blank"], "lead": 2},
            {"path": "k", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "from", "function": "l",
             "steps": [{"first_callee": true}, {"last_callee": true},
                       {"callee_before": {"function": "m", "back": 2}},
                       {"most_called_callee": {"lead": 2}},
                       {"most_called_callee": {"lead": 2, "except": ["n"]}}]},
            {"path": "o", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "from", "function": "k"}
        ]})
        .to_string();
        let read = parse(&text).unwrap();
        assert_eq!(
            read[0].how,
            How::SlotAdd {
                slot: "b".into(),
                add: -6
            }
        );
        assert_eq!(read[0].how.needs(), ["b"]);
        assert_eq!(read[1].how.needs(), ["d", "e", "a"]);
        assert_eq!(
            read[2].how,
            How::Linked {
                calls: Some("g".into()),
                called_by_texts: None,
                only_call: true,
                virtual_slots: Some(vec![3]),
                called_by: Some("h".into()),
            }
        );
        assert_eq!(read[2].how.needs(), ["g", "h"]);
        assert_eq!(
            read[3].how,
            How::Linked {
                calls: Some("g".into()),
                called_by_texts: Some(vec!["Action".into()]),
                only_call: false,
                virtual_slots: None,
                called_by: None,
            }
        );
        assert_eq!(
            read[4].how,
            How::CalledWith {
                texts: vec!["about:blank".into()],
                lead: 2
            }
        );
        assert_eq!(
            read[5].how,
            from(
                "l",
                vec![
                    Step::FirstCallee(true),
                    Step::LastCallee(true),
                    Step::CalleeBefore {
                        function: "m".into(),
                        back: 2
                    },
                    Step::MostCalledCallee {
                        lead: 2,
                        except: vec![]
                    },
                    Step::MostCalledCallee {
                        lead: 2,
                        except: vec!["n".into()]
                    },
                ]
            )
        );
        assert_eq!(read[5].how.needs(), ["l", "m", "n"]);
        assert_eq!(read[6].how, from("k", vec![]));
        // A step set to false, and a link with nothing to start from, are refused.
        let refused = |how: Value| {
            let mut entry = json!({"path": "p", "source": ["x.cc"], "tag": "1.2.3.4"});
            entry
                .as_object_mut()
                .unwrap()
                .extend(how.as_object().unwrap().clone());
            parse(&json!({"schema": 1, "values": [entry]}).to_string()).unwrap_err()
        };
        assert!(refused(
            json!({"kind": "trace", "texts": ["A"], "steps": [{"first_callee": false}]})
        )
        .contains("set to false"));
        assert!(refused(json!({"kind": "linked", "only_call": true})).contains("nothing"));
        // A function the texts' user calls that itself calls nothing has something to look for.
        let leaf = json!({"schema": 1, "values": [{"path": "p", "source": ["x.cc"],
            "tag": "1.2.3.4", "kind": "linked", "called_by_texts": ["A"], "only_call": true}]});
        assert!(parse(&leaf.to_string()).is_ok());
        assert!(
            refused(json!({"kind": "linked", "calls": "a", "called_by_texts": []}))
                .contains("nothing")
        );
        assert!(
            refused(json!({"kind": "called_with", "texts": [], "lead": 2})).contains("nothing")
        );
    }

    #[test]
    fn nfr6_a_slot_moved_by_a_header_count_reads_its_neighbour() {
        // OpenURL is slot 1 of the table at 0x203000. The header declares the wanted virtual 12
        // slots after it.
        let functions: Vec<u32> = (0..16).map(|slot| 0x101000 + slot * 0x10).collect();
        let bodies = functions
            .iter()
            .map(|function| match *function {
                0x101010 => (*function, user(0x101010, 0x201000)),
                _ => (*function, vec![0xC3]),
            })
            .collect();
        let bytes = listed(
            bodies,
            vec![
                (0x201000, text("WebContentsImpl::OpenURL")),
                (0x203000, table(&functions)),
            ],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let slot_add = |slot: &str, add| How::SlotAdd {
            slot: slot.into(),
            add,
        };
        let descriptions = [
            describe(
                "navigation.open_url",
                trace(&["WebContentsImpl::OpenURL"], &[]),
            ),
            describe(
                "_web_contents_table",
                How::TableOf {
                    function: "navigation.open_url".into(),
                    slot: 1,
                },
            ),
            describe(
                "_open_url_slot",
                How::SlotOf {
                    table: "_web_contents_table".into(),
                    function: "navigation.open_url".into(),
                },
            ),
            describe("_visible_slot", slot_add("_open_url_slot", 12)),
            describe(
                "tabs.visible_url",
                How::SlotIn {
                    table: "_web_contents_table".into(),
                    slot: "_visible_slot".into(),
                },
            ),
            describe("_before_slot", slot_add("_open_url_slot", -2)),
            describe(
                "x",
                How::SlotIn {
                    table: "_web_contents_table".into(),
                    slot: "_before_slot".into(),
                },
            ),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["_visible_slot"], 13);
        assert_eq!(found.values["tabs.visible_url"], 0x1010d0);
        // A slot moved before the table's start is not a slot.
        assert!(found.not_found["_before_slot"].contains("outside"));
        assert_eq!(
            found.not_found["x"],
            "needs _before_slot, which was not found"
        );
    }

    #[test]
    fn nfr6_a_slot_with_reads_the_slot_of_every_table_that_holds_the_function() {
        // The frame view's OnPaint at 0x101020 is slot 2 of two tables: the frame view's at
        // 0x203000, which 0x101000 starts, and a subclass's at 0x203100. A stray word at 0x204008
        // holds it too, and the words before it are no table.
        let build = |subclass_bounds: u32| {
            let mut functions = vec![
                (0x101000, user(0x101000, 0x201100)),
                (0x101020, user(0x101020, 0x201000)),
            ];
            for function in [0x101040, 0x101050, 0x101060, 0x101070] {
                functions.push((function, vec![0xC3]));
            }
            listed(
                functions,
                vec![
                    (0x201000, text("BrowserFrameViewWin::OnPaint")),
                    (0x201100, text("BrowserFrameViewWin::First")),
                    (0x203000, table(&[0x101000, 0x101040, 0x101020, 0x101050])),
                    (
                        0x203100,
                        table(&[0x101070, 0x101040, 0x101020, subclass_bounds]),
                    ),
                    (0x204008, table(&[0x101020])),
                ],
            )
        };
        let descriptions = [
            describe(
                "layout.on_paint",
                trace(&["BrowserFrameViewWin::OnPaint"], &[]),
            ),
            describe("_first", trace(&["BrowserFrameViewWin::First"], &[])),
            describe(
                "layout.frame_vtable",
                How::TableOf {
                    function: "_first".into(),
                    slot: 0,
                },
            ),
            describe(
                "_paint_slot",
                How::SlotOf {
                    table: "layout.frame_vtable".into(),
                    function: "layout.on_paint".into(),
                },
            ),
            describe(
                "frame.client_view_slot",
                How::SlotAdd {
                    slot: "_paint_slot".into(),
                    add: 1,
                },
            ),
            describe(
                "frame.client_view_bounds",
                How::SlotWith {
                    function: "layout.on_paint".into(),
                    at: "_paint_slot".into(),
                    slot: "frame.client_view_slot".into(),
                },
            ),
        ];
        let bytes = build(0x101050);
        let pe = PeFile::parse(&bytes).unwrap();
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["frame.client_view_slot"], 3);
        assert_eq!(found.values["frame.client_view_bounds"], 0x101050);
        // Tables that disagree give nothing.
        let bytes = build(0x101060);
        let pe = PeFile::parse(&bytes).unwrap();
        let found = find(&pe, &descriptions);
        assert!(found.not_found["frame.client_view_bounds"].starts_with("2 functions"));
    }

    #[test]
    fn nfr6_a_linked_function_is_the_one_caller_its_calls_leave() {
        // GetTabAtIndex at 0x101000. Its callers: 0x101100 makes a guarded virtual call of slot 3,
        // 0x101200 and 0x101300 one of slot 34, 0x101400 also calls 0x101100, and 0x101800 calls
        // slot 5 without the guard. 0x101500 uses the shortcut histogram and calls 0x101200.
        // 0x101600 uses the side panel action and calls 0x101400 and 0x101700.
        let (index, guard) = (0x101000, 0x205000);
        let slot = |at: u32, load: Piece| {
            code(
                at,
                &[
                    Piece::Call(index),
                    LOAD_TABLE,
                    load,
                    Piece::CallPointer(guard),
                    RET,
                ],
            )
        };
        let slot_3 = || Piece::Raw(&[0x48, 0x8B, 0x40, 0x18]);
        let slot_34 = || Piece::Raw(&[0x48, 0x8B, 0x80, 0x10, 0x01, 0x00, 0x00]);
        let bytes = listed(
            vec![
                (index, user(index, 0x201200)),
                (0x101100, slot(0x101100, slot_3())),
                (0x101200, slot(0x101200, slot_34())),
                (0x101300, slot(0x101300, slot_34())),
                (
                    0x101400,
                    code(0x101400, &[Piece::Call(index), Piece::Call(0x101100), RET]),
                ),
                (
                    0x101500,
                    code(
                        0x101500,
                        &[Piece::Lea(0x201000), Piece::Call(0x101200), RET],
                    ),
                ),
                (
                    0x101600,
                    code(
                        0x101600,
                        &[
                            Piece::Lea(0x201100),
                            Piece::Call(0x101400),
                            Piece::Call(0x101700),
                            RET,
                        ],
                    ),
                ),
                (0x101700, vec![0xC3]),
                (
                    0x101800,
                    code(
                        0x101800,
                        &[
                            Piece::Call(index),
                            LOAD_TABLE,
                            Piece::Raw(&[0xFF, 0x50, 0x28]),
                            RET,
                        ],
                    ),
                ),
            ],
            vec![
                (0x201000, text("Browser.Shortcuts.TriggeredCommandId")),
                (0x201100, text("ContextualTasks.BackButton")),
                (0x201200, text("TabStripModel::GetTabAtIndex")),
            ],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let linked = |only_call, slots: Option<Vec<u32>>, by: Option<&str>| How::Linked {
            calls: Some("_tab_at_index".into()),
            called_by_texts: None,
            only_call,
            virtual_slots: slots,
            called_by: by.map(Into::into),
        };
        let descriptions = [
            describe(
                "_tab_at_index",
                trace(&["TabStripModel::GetTabAtIndex"], &[]),
            ),
            describe(
                "_accelerator_metrics",
                trace(&["Browser.Shortcuts.TriggeredCommandId"], &[]),
            ),
            describe("tabs.tab_at", linked(true, Some(vec![3]), None)),
            describe(
                "tabs.get_group",
                linked(true, Some(vec![34]), Some("_accelerator_metrics")),
            ),
            describe("unguarded", linked(true, Some(vec![5]), None)),
            describe("two", linked(true, Some(vec![34]), None)),
            describe("four", linked(true, None, None)),
            describe(
                "tabs.close_tab",
                How::Linked {
                    calls: Some("_tab_at_index".into()),
                    called_by_texts: Some(vec!["ContextualTasks.BackButton".into()]),
                    only_call: false,
                    virtual_slots: None,
                    called_by: None,
                },
            ),
            describe(
                "pool",
                How::Linked {
                    calls: None,
                    called_by_texts: Some(vec!["ContextualTasks.BackButton".into()]),
                    only_call: false,
                    virtual_slots: None,
                    called_by: None,
                },
            ),
            describe(
                "leaf",
                How::Linked {
                    calls: None,
                    called_by_texts: Some(vec!["ContextualTasks.BackButton".into()]),
                    only_call: true,
                    virtual_slots: Some(vec![]),
                    called_by: None,
                },
            ),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["tabs.tab_at"], 0x101100);
        assert_eq!(found.values["tabs.get_group"], 0x101200);
        assert_eq!(found.values["unguarded"], 0x101800);
        assert_eq!(found.values["tabs.close_tab"], 0x101400);
        assert!(found.not_found["two"].starts_with("2 functions linked"));
        assert!(found.not_found["four"].starts_with("4 functions linked"));
        // The side panel action's function calls two functions, and nothing narrows them.
        assert!(found.not_found["pool"].starts_with("2 functions linked"));
        // Of those two, only 0x101700 calls nothing, as a function that only fills in a small
        // value does.
        assert_eq!(found.values["leaf"], 0x101700);
    }

    #[test]
    fn nfr6_the_call_that_takes_a_text_is_the_one_most_uses_feed() {
        // GURL's constructor at 0x101000 is called right after three uses of "about:blank", and
        // 0x101010 after one. A call before a use, or after a return, does not count.
        let (text_at, gurl, other) = (0x201000, 0x101000, 0x101010);
        let bytes = listed(
            vec![
                (gurl, vec![0xC3]),
                (other, vec![0xC3]),
                (
                    0x101100,
                    code(
                        0x101100,
                        &[
                            Piece::Call(other),
                            Piece::Lea(text_at),
                            Piece::Call(gurl),
                            RET,
                        ],
                    ),
                ),
                (
                    0x101200,
                    code(0x101200, &[Piece::Lea(text_at), Piece::Call(gurl), RET]),
                ),
                (
                    0x101300,
                    code(
                        0x101300,
                        &[
                            Piece::Lea(text_at),
                            Piece::Raw(&[0x48, 0x8B, 0x40, 0x18]),
                            Piece::Call(gurl),
                            RET,
                        ],
                    ),
                ),
                (
                    0x101400,
                    code(0x101400, &[Piece::Lea(text_at), Piece::Call(other), RET]),
                ),
                (
                    0x101500,
                    code(
                        0x101500,
                        &[Piece::Lea(text_at), RET, Piece::Call(other), RET],
                    ),
                ),
            ],
            vec![(text_at, text("about:blank"))],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let called_with = |texts: &[&str], lead| {
            let how = How::CalledWith {
                texts: texts.iter().map(|text| (*text).to_owned()).collect(),
                lead,
            };
            find(&pe, &[describe("navigation.gurl_from_text", how)])
        };
        let path = "navigation.gurl_from_text";
        assert_eq!(
            called_with(&["about:blank"], 3).values[path],
            u64::from(gurl)
        );
        assert!(called_with(&["about:blank"], 4).not_found[path].contains("3 uses against 1"));
        assert!(called_with(&["about:none"], 2).not_found[path].contains("none of the texts"));
    }

    #[test]
    fn nfr6_steps_read_the_calls_of_a_function_without_the_cookie_check() {
        // chrome::NewTab at 0x101000 calls GURL() at 0x101100, AddAndReturnTabAt at 0x101110,
        // ~GURL at 0x101120, operator new at 0x101130, ~GURL again, and last the cookie check at
        // 0x101140. Other code calls operator new from 10 places, ~GURL from 3 and the cookie
        // check from 30.
        let (empty, add, drop, new, check, cookie) =
            (0x101100, 0x101110, 0x101120, 0x101130, 0x101140, 0x206000);
        let mut functions = vec![
            (
                0x101000,
                code(
                    0x101000,
                    &[
                        Piece::Lea(0x201000),
                        Piece::Call(empty),
                        Piece::Call(add),
                        Piece::Call(drop),
                        Piece::Call(new),
                        Piece::Call(drop),
                        Piece::Call(check),
                        RET,
                    ],
                ),
            ),
            (check, cookie_check(check, cookie)),
        ];
        for function in [empty, add, drop, new] {
            functions.push((function, vec![0xC3]));
        }
        for index in 0..43u32 {
            let at = 0x102000 + index * 0x20;
            let to = match index {
                0..10 => new,
                10..13 => drop,
                _ => check,
            };
            functions.push((at, caller(at, to)));
        }
        let plain = listed(functions, vec![(0x201000, text("NewTab"))]);
        let mut guarded = plain.clone();
        with_security_cookie(&mut guarded, cookie);
        let most_called = |lead, except: &[&str]| Step::MostCalledCallee {
            lead,
            except: except.iter().map(|path| (*path).to_owned()).collect(),
        };
        let before = |back| Step::CalleeBefore {
            function: "navigation.gurl_drop".into(),
            back,
        };
        let descriptions = [
            describe("tabs.new_tab", trace(&["NewTab"], &[])),
            describe(
                "tabs.allocate",
                from("tabs.new_tab", vec![most_called(2, &[])]),
            ),
            describe("split.allocate", from("tabs.allocate", vec![])),
            describe(
                "navigation.gurl_drop",
                from("tabs.new_tab", vec![most_called(2, &["tabs.allocate"])]),
            ),
            describe(
                "navigation.gurl_empty",
                from("tabs.new_tab", vec![before(2)]),
            ),
            describe("far", from("tabs.new_tab", vec![before(3)])),
            describe("lead", from("tabs.new_tab", vec![most_called(3, &[])])),
            describe("first", trace(&["NewTab"], &[Step::FirstCallee(true)])),
            describe("last", trace(&["NewTab"], &[Step::LastCallee(true)])),
        ];
        let pe = PeFile::parse(&guarded).unwrap();
        assert_eq!(pe.security_cookie(), Some(cookie));
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["tabs.allocate"], u64::from(new));
        assert_eq!(found.values["split.allocate"], u64::from(new));
        assert_eq!(found.values["navigation.gurl_drop"], u64::from(drop));
        assert_eq!(found.values["navigation.gurl_empty"], u64::from(empty));
        assert_eq!(found.values["first"], u64::from(empty));
        assert_eq!(found.values["last"], u64::from(drop));
        assert!(found.not_found["far"].contains("not 3"));
        assert!(found.not_found["lead"]
            .starts_with("no callee leads by 3 times: 11 call sites against 5"));
        // Without the load config nothing names the cookie check, and it counts like any call.
        let pe = PeFile::parse(&plain).unwrap();
        assert_eq!(pe.security_cookie(), None);
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["tabs.allocate"], u64::from(check));
        assert_eq!(found.values["last"], u64::from(check));
    }

    #[test]
    fn nfr6_the_kinds_for_the_window_feature_tab_moves_and_page_focus_are_read_from_json() {
        let text = json!({"schema": 1, "values": [
            {"path": "a", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "from", "function": "b",
             "steps": [{"callee_with_second_argument": 2}, {"first_branch": true}]},
            {"path": "c", "source": ["x.h"], "tag": "1.2.3.4", "kind": "this_member",
             "function": "a", "width": 4},
            {"path": "d", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "tested_before_text",
             "texts": ["Failed"]},
            {"path": "e", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "called_next_after",
             "function": "d", "called_by_texts": ["Failed"]},
            {"path": "f", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "table_after_text",
             "texts": ["View::FocusBehavior"], "also": ["FocusBehavior"]},
            {"path": "g", "source": ["x.h"], "tag": "1.2.3.4", "kind": "virtual_slot",
             "function": "f"}
        ]})
        .to_string();
        let read = parse(&text).unwrap();
        assert_eq!(
            read[0].how,
            from(
                "b",
                vec![Step::CalleeWithSecondArgument(2), Step::FirstBranch(true)]
            )
        );
        assert_eq!(
            read[1].how,
            How::ThisMember {
                function: "a".into(),
                width: 4
            }
        );
        assert_eq!(read[1].how.needs(), ["a"]);
        assert!(read[2].how.needs().is_empty());
        assert_eq!(read[3].how.needs(), ["d"]);
        assert_eq!(
            read[4].how,
            How::TableAfterText {
                texts: vec!["View::FocusBehavior".into()],
                also: vec!["FocusBehavior".into()],
            }
        );
        assert!(read[4].how.needs().is_empty());
        assert_eq!(read[5].how.needs(), ["f"]);
        let refused = |how: Value| {
            let mut entry = json!({"path": "p", "source": ["x.cc"], "tag": "1.2.3.4"});
            entry
                .as_object_mut()
                .unwrap()
                .extend(how.as_object().unwrap().clone());
            parse(&json!({"schema": 1, "values": [entry]}).to_string()).unwrap_err()
        };
        assert!(refused(
            json!({"kind": "from", "function": "b", "steps": [{"first_branch": false}]})
        )
        .contains("set to false"));
        assert!(
            refused(json!({"kind": "this_member", "function": "a", "width": 3}))
                .contains("nothing")
        );
        assert!(refused(json!({"kind": "tested_before_text", "texts": []})).contains("nothing"));
        assert!(refused(
            json!({"kind": "called_next_after", "function": "d", "called_by_texts": []})
        )
        .contains("nothing"));
        assert!(refused(json!({"kind": "table_after_text", "texts": []})).contains("nothing"));
    }

    #[test]
    fn nfr6_the_checks_of_a_step_and_the_filler_kind_are_read_from_json() {
        let text = json!({"schema": 1, "values": [
            {"path": "a", "source": ["x.cc"], "tag": "1.2.3.4", "kind": "from", "function": "b",
             "steps": [{"callee_nth": 0}, {"call_sites_least": 500}, {"at_most_bytes": 256},
                       {"calls_itself": true}, {"calls": "c"},
                       {"fills_this_at_most_bytes": 128}]},
            {"path": "d", "source": ["x.h"], "tag": "1.2.3.4", "kind": "filler_beside",
             "beside": "c", "call_sites_least": 500, "at_most_bytes": 128}
        ]})
        .to_string();
        let read = parse(&text).unwrap();
        assert_eq!(
            read[0].how,
            from(
                "b",
                vec![
                    Step::CalleeNth(0),
                    Step::CallSitesLeast(500),
                    Step::AtMostBytes(256),
                    Step::CallsItself(true),
                    Step::Calls("c".into()),
                    Step::FillsThisAtMostBytes(128),
                ]
            )
        );
        assert_eq!(read[0].how.needs(), ["b", "c"]);
        assert_eq!(
            read[1].how,
            How::FillerBeside {
                beside: "c".into(),
                call_sites_least: 500,
                at_most_bytes: 128,
            }
        );
        assert_eq!(read[1].how.needs(), ["c"]);
        let refused = |how: Value| {
            let mut entry = json!({"path": "p", "source": ["x.cc"], "tag": "1.2.3.4"});
            entry
                .as_object_mut()
                .unwrap()
                .extend(how.as_object().unwrap().clone());
            parse(&json!({"schema": 1, "values": [entry]}).to_string()).unwrap_err()
        };
        assert!(refused(
            json!({"kind": "from", "function": "b", "steps": [{"calls_itself": false}]})
        )
        .contains("set to false"));
        for check in [
            "call_sites_least",
            "at_most_bytes",
            "fills_this_at_most_bytes",
        ] {
            assert!(
                refused(json!({"kind": "from", "function": "b", "steps": [{check: 0}]}))
                    .contains("asks nothing"),
                "{check}"
            );
        }
        assert!(refused(json!({"kind": "filler_beside", "beside": "c",
                               "call_sites_least": 0, "at_most_bytes": 128}))
        .contains("nothing"));
        assert!(refused(json!({"kind": "filler_beside", "beside": "c",
                               "call_sites_least": 500, "at_most_bytes": 0}))
        .contains("nothing"));
    }

    /// `mov rax, rcx; xorps xmm0, xmm0; movups [rcx], xmm0; ret`: a constructor that only gives
    /// its members their first values. 10 bytes.
    const FILLER: &[u8] = &[0x48, 0x89, 0xC8, 0x0F, 0x57, 0xC0, 0x0F, 0x11, 0x01, 0xC3];

    /// A module of listed functions, code the exception table does not list, and data.
    fn listed_with_leaves(
        functions: Vec<(u32, Vec<u8>)>,
        leaves: Vec<(u32, Vec<u8>)>,
        data: Vec<(u32, Vec<u8>)>,
    ) -> Vec<u8> {
        let ranges: Vec<(u32, u32)> = functions
            .iter()
            .map(|(at, code)| (*at, at + code.len() as u32))
            .collect();
        let mut parts = functions;
        parts.extend(leaves);
        parts.extend(data);
        module(&parts, &ranges)
    }

    #[test]
    fn nfr6_a_check_passes_the_function_on_or_gives_no_value() {
        // The function at 0x101000 calls, in this order: a filling constructor, a function that
        // returns its object but calls, one that branches, one that returns something else, a
        // destructor that calls itself, the destructor of a class that owns one of those, a
        // function without unwind data that the next function follows with no padding, and one
        // without unwind data whose jump passes over its first return.
        let (start, filler, calling, branching, not_this): (u32, u32, u32, u32, u32) =
            (0x101000, 0x101100, 0x101200, 0x101300, 0x101400);
        let (drop, owner, packed, cold, passing): (u32, u32, u32, u32, u32) =
            (0x101500, 0x101600, 0x101700, 0x101800, 0x101900);
        let mut functions = vec![
            (
                start,
                code(
                    start,
                    &[
                        Piece::Lea(0x201000),
                        Piece::Call(filler),
                        Piece::Call(calling),
                        Piece::Call(branching),
                        Piece::Call(not_this),
                        Piece::Call(drop),
                        Piece::Call(owner),
                        Piece::Call(packed),
                        Piece::Call(passing),
                        RET,
                    ],
                ),
            ),
            (
                calling,
                code(
                    calling,
                    &[Piece::Raw(&[0x48, 0x89, 0xC8]), Piece::Call(filler), RET],
                ),
            ),
            (drop, caller(drop, drop)),
            (owner, caller(owner, drop)),
            (cold, vec![0xC3]),
        ];
        for index in 0..5u32 {
            let at = 0x102000 + index * 0x20;
            functions.push((at, caller(at, filler)));
        }
        // `mov rax, [rcx + 8]; test rax, rax; je cold; jmp cold`, 18 bytes, then the next
        // function's `push rsi; ret` with no padding between.
        let mut packed_code = vec![0x48, 0x8B, 0x41, 0x08, 0x48, 0x85, 0xC0, 0x0F, 0x84];
        packed_code.extend((cold as i32 - (packed as i32 + 13)).to_le_bytes());
        packed_code.push(0xE9);
        packed_code.extend((cold as i32 - (packed as i32 + 18)).to_le_bytes());
        assert_eq!(packed_code.len(), 18);
        packed_code.extend([0x56, 0xC3]);
        let leaves = vec![
            (filler, FILLER.to_vec()),
            // `mov rax, rcx; test rcx, rcx; je +0; ret`.
            (
                branching,
                vec![0x48, 0x89, 0xC8, 0x48, 0x85, 0xC9, 0x74, 0x00, 0xC3],
            ),
            // `xor eax, eax; ret`.
            (not_this, vec![0x31, 0xC0, 0xC3]),
            (packed, packed_code),
            // `test rcx, rcx; je +1; ret; mov rax, rcx; ret`: 10 bytes.
            (
                passing,
                vec![0x48, 0x85, 0xC9, 0x74, 0x01, 0xC3, 0x48, 0x89, 0xC8, 0xC3],
            ),
        ];
        let bytes = listed_with_leaves(functions, leaves, vec![(0x201000, text("Start"))]);
        let nth = |index, check: Step| from("start", vec![Step::CalleeNth(index), check]);
        let descriptions = [
            describe("start", trace(&["Start"], &[])),
            describe("filler", nth(0, Step::FillsThisAtMostBytes(10))),
            describe("filler_tight", nth(0, Step::FillsThisAtMostBytes(9))),
            describe("calling", nth(1, Step::FillsThisAtMostBytes(64))),
            describe("branching", nth(2, Step::FillsThisAtMostBytes(64))),
            describe("not_this", nth(3, Step::FillsThisAtMostBytes(64))),
            describe("drop", nth(4, Step::CallsItself(true))),
            describe("owner_itself", nth(5, Step::CallsItself(true))),
            describe("owner", nth(5, Step::Calls("drop".into()))),
            describe("drop_owner", nth(4, Step::Calls("owner".into()))),
            describe("sites", nth(0, Step::CallSitesLeast(7))),
            describe("sites_more", nth(0, Step::CallSitesLeast(8))),
            describe("listed_size", nth(5, Step::AtMostBytes(14))),
            describe("listed_tight", nth(5, Step::AtMostBytes(13))),
            describe("packed", nth(6, Step::AtMostBytes(18))),
            describe("packed_tight", nth(6, Step::AtMostBytes(17))),
            describe("passing", nth(7, Step::AtMostBytes(10))),
            describe("passing_tight", nth(7, Step::AtMostBytes(9))),
        ];
        let pe = PeFile::parse(&bytes).unwrap();
        let found = find(&pe, &descriptions);
        for (path, function) in [
            ("filler", filler),
            ("drop", drop),
            ("owner", owner),
            ("sites", filler),
            ("listed_size", owner),
            ("packed", packed),
            ("passing", passing),
        ] {
            assert_eq!(
                found.values.get(path),
                Some(&u64::from(function)),
                "{path}: {:?}",
                found.not_found.get(path)
            );
        }
        for (path, reason) in [
            ("filler_tight", "is larger than 0x9 bytes"),
            ("calling", "calls or jumps at 0x101203"),
            ("branching", "calls or jumps at 0x101306"),
            ("not_this", "does not return its object"),
            ("owner_itself", "does not call itself"),
            ("drop_owner", "does not call 0x101600"),
            ("sites_more", "is called from 7 places, not 8 or more"),
            ("listed_tight", "is not a function of at most 0xd bytes"),
            ("packed_tight", "is not a function of at most 0x11 bytes"),
            ("passing_tight", "is not a function of at most 0x9 bytes"),
        ] {
            assert!(
                found
                    .not_found
                    .get(path)
                    .is_some_and(|why| why.contains(reason)),
                "{path}: {:?} {:?}",
                found.not_found.get(path),
                found.values.get(path)
            );
        }
    }

    #[test]
    fn nfr6_the_constructor_that_takes_nothing_is_the_filler_called_beside_the_destructor() {
        // Three filling constructors without unwind data. `empty` is called from 6 places, 4 of
        // them in a function that also calls the destructor. `other` is called from 6 places, 1
        // of them beside the destructor. `rare` is called from 3 places, all beside it.
        let (drop, empty, other, rare): (u32, u32, u32, u32) =
            (0x101000, 0x101100, 0x101200, 0x101300);
        let (displayer, add, new_tab_a, new_tab_b): (u32, u32, u32, u32) =
            (0x101400, 0x101500, 0x101600, 0x101700);
        // A function that calls `first` and then the destructor.
        let both = |at: u32, first: u32| {
            code(
                at,
                &[
                    Piece::Raw(&[0x48, 0x83, 0xEC, 0x28]),
                    Piece::Call(first),
                    Piece::Call(drop),
                    Piece::Raw(&[0x48, 0x83, 0xC4, 0x28, 0xC3]),
                ],
            )
        };
        // chrome::NewTab as a build that makes its GURL() in place compiles it: the call two
        // before the first ~GURL is another function. And as a build that calls the constructor.
        let new_tab = |at: u32, text_at: u32, before: u32| {
            code(
                at,
                &[
                    Piece::Lea(text_at),
                    Piece::Call(before),
                    Piece::Call(add),
                    Piece::Call(drop),
                    RET,
                ],
            )
        };
        let mut functions = vec![
            (drop, user(drop, 0x201000)),
            (displayer, caller(displayer, add)),
            (add, vec![0xC3]),
            (new_tab_a, new_tab(new_tab_a, 0x201010, displayer)),
            (new_tab_b, new_tab(new_tab_b, 0x201020, empty)),
        ];
        let mut at = 0x102000;
        let mut place = |code: &dyn Fn(u32) -> Vec<u8>| {
            functions.push((at, code(at)));
            at += 0x40;
        };
        for _ in 0..3 {
            place(&|at: u32| both(at, empty));
            place(&|at: u32| both(at, rare));
        }
        for _ in 0..2 {
            place(&|at: u32| caller(at, empty));
        }
        place(&|at: u32| both(at, other));
        for _ in 0..5 {
            place(&|at: u32| caller(at, other));
        }
        let leaves = vec![
            (empty, FILLER.to_vec()),
            (other, FILLER.to_vec()),
            (rare, FILLER.to_vec()),
        ];
        let data = vec![
            (0x201000, text("Drop")),
            (0x201010, text("NewTabA")),
            (0x201020, text("NewTabB")),
        ];
        let bytes = listed_with_leaves(functions, leaves, data);
        let beside = |call_sites_least, at_most_bytes| How::FillerBeside {
            beside: "navigation.gurl_drop".into(),
            call_sites_least,
            at_most_bytes,
        };
        let in_new_tab = |new_tab: &str| {
            from(
                new_tab,
                vec![
                    Step::CalleeBefore {
                        function: "navigation.gurl_drop".into(),
                        back: 2,
                    },
                    Step::FillsThisAtMostBytes(16),
                    Step::CallSitesLeast(4),
                ],
            )
        };
        let agreed = |values: &[&str]| How::Agreed {
            values: values.iter().map(|path| (*path).to_owned()).collect(),
        };
        let descriptions = [
            describe("navigation.gurl_drop", trace(&["Drop"], &[])),
            describe("beside", beside(4, 16)),
            describe("beside_three", beside(3, 16)),
            describe("beside_tight", beside(4, 9)),
            describe("a.new_tab", trace(&["NewTabA"], &[])),
            describe("b.new_tab", trace(&["NewTabB"], &[])),
            describe("a.in_new_tab", in_new_tab("a.new_tab")),
            describe("b.in_new_tab", in_new_tab("b.new_tab")),
            describe("a.gurl_empty", agreed(&["a.in_new_tab", "beside"])),
            describe("b.gurl_empty", agreed(&["b.in_new_tab", "beside"])),
        ];
        let pe = PeFile::parse(&bytes).unwrap();
        let found = find(&pe, &descriptions);
        assert_eq!(
            found.values.get("beside"),
            Some(&u64::from(empty)),
            "{:?}",
            found.not_found.get("beside")
        );
        // With `rare` let in, two functions are mostly called beside the destructor.
        assert!(
            found.not_found["beside_three"].starts_with("2 functions"),
            "{}",
            found.not_found["beside_three"]
        );
        assert!(
            found.not_found["beside_tight"].starts_with("no functions"),
            "{}",
            found.not_found["beside_tight"]
        );
        // The call before AddAndReturnTabAt is not the constructor where it was made in place.
        // That way gives nothing there, never the function that happens to be called.
        assert!(
            found.not_found["a.in_new_tab"].contains("calls or jumps"),
            "{}",
            found.not_found["a.in_new_tab"]
        );
        assert_eq!(found.values["b.in_new_tab"], u64::from(empty));
        assert_eq!(found.values["a.gurl_empty"], u64::from(empty));
        assert_eq!(found.values["b.gurl_empty"], u64::from(empty));
    }

    /// The last step of a checked-in description.
    fn checked_in_last_step(path: &str) -> Step {
        match checked_in_how(path) {
            How::From { steps, .. } | How::Trace { steps, .. } => {
                steps.last().cloned().expect("a step")
            }
            other => panic!("{path} is {other:?}"),
        }
    }

    #[test]
    fn nfr6_the_constructor_that_takes_nothing_is_described_two_ways_that_must_agree() {
        // Neither way is a bare place in chrome::NewTab: a build that makes its GURL() in place
        // has another call there.
        assert_eq!(
            checked_in_how("navigation.gurl_empty"),
            How::Agreed {
                values: vec![
                    "_gurl_empty_in_new_tab".into(),
                    "_gurl_empty_beside_drop".into()
                ],
            }
        );
        assert_eq!(
            checked_in_last_step("_gurl_empty_in_new_tab"),
            Step::CallSitesLeast(500)
        );
        assert!(matches!(
            checked_in_how("_gurl_empty_beside_drop"),
            How::FillerBeside { .. }
        ));
    }

    #[test]
    fn nfr6_the_checked_in_steps_by_place_in_tab_and_address_code_end_in_a_check() {
        assert_eq!(
            checked_in_last_step("_tab_at_index"),
            Step::CallSitesLeast(32)
        );
        assert_eq!(
            checked_in_last_step("tabs.allocate"),
            Step::CallSitesLeast(50000)
        );
        assert_eq!(
            checked_in_last_step("navigation.gurl_drop"),
            Step::CallsItself(true)
        );
        assert_eq!(
            checked_in_last_step("tabs.has_group"),
            Step::CallSitesLeast(16)
        );
        assert_eq!(
            checked_in_last_step("navigation.open_url_params_drop"),
            Step::Calls("navigation.gurl_drop".into())
        );
    }

    #[test]
    fn nfr6_the_window_feature_answer_and_the_browser_type_are_read_from_the_new_tab_command() {
        // chrome::NewTab at 0x101000 calls 0x101300 with edx 3, the wrapper 0x101100 with edx 2,
        // and 0x101400 with edx 2 overwritten by `mov edx, eax`. The wrapper, which the exception
        // table does not list, is `xor r8d, r8d; jmp 0x101200`. 0x101200 copies `this` to rsi,
        // reads the dword at +0x10 from rcx and from rsi, and the dword at +0x18 from rcx only after
        // a call. 0x101500 reads two dword members.
        let (new_tab, wrapper, answer, other, overwritten, two) =
            (0x101000, 0x101100, 0x101200, 0x101300, 0x101400, 0x101500);
        let mut wrapper_code = vec![0x45, 0x31, 0xC0, 0xE9];
        wrapper_code.extend(((answer as i64 - (wrapper as i64 + 8)) as i32).to_le_bytes());
        let new_tab_code = code(
            new_tab,
            &[
                Piece::Lea(0x201000),
                Piece::Raw(&[0xBA, 0x03, 0x00, 0x00, 0x00]),
                Piece::Call(other),
                Piece::Raw(&[0xBA, 0x02, 0x00, 0x00, 0x00]),
                Piece::Call(wrapper),
                Piece::Raw(&[0xBA, 0x02, 0x00, 0x00, 0x00, 0x89, 0xC2]),
                Piece::Call(overwritten),
                RET,
            ],
        );
        let answer_code = code(
            answer,
            &[
                // push rsi; mov rsi, rcx; mov eax, [rcx+10h]; mov al, [rsi+14h]
                Piece::Raw(&[0x56, 0x48, 0x89, 0xCE, 0x8B, 0x41, 0x10, 0x8A, 0x46, 0x14]),
                Piece::Call(other),
                // mov ecx, [rcx+18h]; mov eax, [rsi+10h]; pop rsi
                Piece::Raw(&[0x8B, 0x49, 0x18, 0x8B, 0x46, 0x10, 0x5E]),
                RET,
            ],
        );
        // mov eax, [rcx+10h]; mov edx, [rcx+18h]; ret
        let two_code = vec![0x8B, 0x41, 0x10, 0x8B, 0x51, 0x18, 0xC3];
        let mut ranges = vec![];
        let mut parts = vec![(0x201000, text("NewTab"))];
        for (at, body) in [
            (new_tab, new_tab_code),
            (answer, answer_code),
            (other, vec![0xC3]),
            (overwritten, vec![0xC3]),
            (two, two_code),
        ] {
            ranges.push((at, at + body.len() as u32));
            parts.push((at, body));
        }
        parts.push((wrapper, wrapper_code));
        let bytes = module(&parts, &ranges);
        let pe = PeFile::parse(&bytes).unwrap();
        let with = |value| from("tabs.new_tab", vec![Step::CalleeWithSecondArgument(value)]);
        let member = |function: &str| How::ThisMember {
            function: function.into(),
            width: 4,
        };
        let descriptions = [
            describe("tabs.new_tab", trace(&["NewTab"], &[])),
            describe("_supports_window_feature", with(2)),
            describe(
                "app_window.feature_impl",
                from("_supports_window_feature", vec![Step::FirstBranch(true)]),
            ),
            describe("app_window.browser_type", member("app_window.feature_impl")),
            describe("three", with(3)),
            describe("five", with(5)),
            describe(
                "wide",
                How::ThisMember {
                    function: "app_window.feature_impl".into(),
                    width: 8,
                },
            ),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["_supports_window_feature"], u64::from(wrapper));
        assert_eq!(found.values["app_window.feature_impl"], u64::from(answer));
        assert_eq!(found.values["app_window.browser_type"], 0x10);
        assert_eq!(found.values["three"], u64::from(other));
        assert!(found.not_found["five"].starts_with("no functions"));
        assert!(found.not_found["wide"].starts_with("no members"));
        // A function that reads two dword members of `this` gives neither.
        let bare = bare_finder(&pe);
        assert!(bare
            .this_member(two, 4)
            .unwrap_err()
            .starts_with("2 members"));
        assert_eq!(bare.this_member(answer, 4), Ok(0x10));
    }

    #[test]
    fn nfr6_tab_moves_are_the_tested_call_before_the_error_text_and_the_call_after_it() {
        // MigrateTabs at 0x101000: `call detach; test rax, rax; je error; call insert; call x;
        // ret`, then the error block `lea rcx, ["Failed to detach tab"]; call z; ret`. 0x101200
        // calls detach then insert, 0x101300 detach then y. 0x101400 uses "Other" and calls insert
        // and y.
        let (detach, insert, x, y, z) = (0x101100, 0x101110, 0x101120, 0x101130, 0x101140);
        let migrate = 0x101000u32;
        let mut migrate_code = code(
            migrate,
            &[
                Piece::Call(detach),
                Piece::Raw(&[0x48, 0x85, 0xC0, 0x0F, 0x84, 0x0B, 0x00, 0x00, 0x00]),
                Piece::Call(insert),
                Piece::Call(x),
                RET,
            ],
        );
        assert_eq!(migrate_code.len(), 0x19);
        migrate_code.extend(code(
            migrate + 0x19,
            &[Piece::Lea(0x201000), Piece::Call(z), RET],
        ));
        let mut functions = vec![
            (migrate, migrate_code),
            (
                0x101200,
                code(0x101200, &[Piece::Call(detach), Piece::Call(insert), RET]),
            ),
            (
                0x101300,
                code(0x101300, &[Piece::Call(detach), Piece::Call(y), RET]),
            ),
            (
                0x101400,
                code(
                    0x101400,
                    &[
                        Piece::Lea(0x201100),
                        Piece::Call(insert),
                        Piece::Call(y),
                        RET,
                    ],
                ),
            ),
        ];
        for function in [detach, insert, x, y, z] {
            functions.push((function, vec![0xC3]));
        }
        let bytes = listed(
            functions,
            vec![
                (0x201000, text("Failed to detach tab")),
                (0x201100, text("Other")),
            ],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let after = |texts: &[&str]| How::CalledNextAfter {
            function: "app_window.detach".into(),
            called_by_texts: texts.iter().map(|text| (*text).to_owned()).collect(),
            callers_least: 1,
        };
        let descriptions = [
            describe(
                "app_window.detach",
                How::TestedBeforeText {
                    texts: vec!["Failed to detach tab".into()],
                },
            ),
            describe("app_window.insert", after(&["Failed to detach tab"])),
            describe("both", after(&["Other"])),
            describe(
                "missing",
                How::TestedBeforeText {
                    texts: vec!["Not held".into()],
                },
            ),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["app_window.detach"], u64::from(detach));
        assert_eq!(found.values["app_window.insert"], u64::from(insert));
        // A function that calls both functions called next after detach leaves two.
        assert!(found.not_found["both"].starts_with("2 functions"));
        assert!(found.not_found["missing"].contains("none of the texts"));
        // A text whose use no tested call leads to gives nothing.
        let bare = bare_finder(&pe);
        assert!(bare
            .tested_before_text(&["Other".to_owned()])
            .unwrap_err()
            .starts_with("no functions"));
    }

    #[test]
    fn nfr6_a_function_one_caller_alone_calls_next_is_left_out_where_two_callers_are_asked() {
        // MigrateTabs at 0x101000 calls detach, insert and a helper. 0x101200 and 0x101300 call
        // detach then insert, as two callers do in public source. 0x101400, code a browser added,
        // calls detach then the helper.
        let (detach, insert, helper, z) = (0x101100, 0x101110, 0x101120, 0x101140);
        let migrate = 0x101000u32;
        let mut migrate_code = code(
            migrate,
            &[
                Piece::Call(detach),
                Piece::Raw(&[0x48, 0x85, 0xC0, 0x0F, 0x84, 0x0B, 0x00, 0x00, 0x00]),
                Piece::Call(insert),
                Piece::Call(helper),
                RET,
            ],
        );
        assert_eq!(migrate_code.len(), 0x19);
        migrate_code.extend(code(
            migrate + 0x19,
            &[Piece::Lea(0x201000), Piece::Call(z), RET],
        ));
        let mut functions = vec![(migrate, migrate_code)];
        for (caller, next) in [(0x101200, insert), (0x101300, insert), (0x101400, helper)] {
            functions.push((
                caller,
                code(caller, &[Piece::Call(detach), Piece::Call(next), RET]),
            ));
        }
        for function in [detach, insert, helper, z] {
            functions.push((function, vec![0xC3]));
        }
        let bytes = listed(functions, vec![(0x201000, text("Failed to detach tab"))]);
        let pe = PeFile::parse(&bytes).unwrap();
        let after = |callers_least| How::CalledNextAfter {
            function: "app_window.detach".into(),
            called_by_texts: vec!["Failed to detach tab".into()],
            callers_least,
        };
        let descriptions = [
            describe(
                "app_window.detach",
                How::TestedBeforeText {
                    texts: vec!["Failed to detach tab".into()],
                },
            ),
            describe("any", after(1)),
            describe("app_window.insert", after(2)),
            describe("three", after(3)),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["app_window.detach"], u64::from(detach));
        // Either function is called next by some caller, so one caller is not enough to choose.
        assert!(found.not_found["any"].starts_with("2 functions"));
        assert_eq!(found.values["app_window.insert"], u64::from(insert));
        // No function is called next by three callers.
        assert!(found.not_found["three"].starts_with("no functions"));
        // The checked-in description asks for the two callers public source shows.
        assert!(matches!(
            checked_in_how("app_window.insert"),
            How::CalledNextAfter {
                callers_least: 2,
                ..
            }
        ));
        // Unsaid, one caller is asked for, and none is refused.
        let entry = |more: Value| {
            let mut entry = json!({"path": "p", "source": ["x.cc"], "tag": "1.2.3.4",
                "kind": "called_next_after", "function": "d", "called_by_texts": ["Failed"]});
            entry
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            parse(&json!({"schema": 1, "values": [entry]}).to_string())
        };
        assert!(matches!(
            entry(json!({})).unwrap()[0].how,
            How::CalledNextAfter {
                callers_least: 1,
                ..
            }
        ));
        assert!(entry(json!({"callers_least": 0}))
            .unwrap_err()
            .contains("nothing"));
    }

    #[test]
    fn nfr6_a_value_two_descriptions_read_is_the_one_they_agree_on() {
        // 0x101000 uses "Reads" and reads the dword at +0x10 of `this`: `mov eax, [rcx+10h]`.
        // 0x101100 uses "Other" and reads the one at +0x18. 0x101200 uses "None" and reads none.
        let bytes = listed(
            vec![
                (
                    0x101000,
                    code(
                        0x101000,
                        &[Piece::Raw(&[0x8B, 0x41, 0x10]), Piece::Lea(0x201000), RET],
                    ),
                ),
                (
                    0x101100,
                    code(
                        0x101100,
                        &[Piece::Raw(&[0x8B, 0x41, 0x18]), Piece::Lea(0x201100), RET],
                    ),
                ),
                (0x101200, code(0x101200, &[Piece::Lea(0x201200), RET])),
            ],
            vec![
                (0x201000, text("Reads")),
                (0x201100, text("Other")),
                (0x201200, text("None")),
            ],
        );
        let pe = PeFile::parse(&bytes).unwrap();
        let member = |function: &str| How::ThisMember {
            function: function.into(),
            width: 4,
        };
        let agreed = |values: &[&str]| How::Agreed {
            values: values.iter().map(|value| (*value).to_owned()).collect(),
        };
        let descriptions = [
            describe("_reads", trace(&["Reads"], &[])),
            describe("_other", trace(&["Other"], &[])),
            describe("_none", trace(&["None"], &[])),
            describe("_inside", member("_reads")),
            describe("_apart", member("_other")),
            describe("_nothing", member("_none")),
            // One way finds the member and the other finds nothing: the value is the one found.
            describe("one", agreed(&["_nothing", "_inside"])),
            // The two ways differ, so neither is taken.
            describe("differ", agreed(&["_inside", "_apart"])),
            // No way finds a value, and a way without a description counts as none.
            describe("none", agreed(&["_nothing", "_undescribed"])),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(found.values["_inside"], 0x10);
        assert_eq!(found.values["_apart"], 0x18);
        assert_eq!(found.values["one"], 0x10);
        assert!(found.not_found["differ"].starts_with("2 values"));
        assert!(found.not_found["none"].starts_with("no values"));
        assert_eq!(descriptions[6].how.needs(), ["_nothing", "_inside"]);
        // The checked-in browser type of SupportsWindowFeature is read both ways.
        assert_eq!(
            checked_in_how("app_window.feature_outer.browser_type"),
            agreed(&["_feature_outer_own_type", "app_window.browser_type"])
        );
        let empty = json!({"schema": 1, "values": [{"path": "p", "source": ["x.cc"],
            "tag": "1.2.3.4", "kind": "agreed", "values": []}]});
        assert!(parse(&empty.to_string()).unwrap_err().contains("nothing"));
    }

    /// How the checked-in descriptions find a value.
    fn checked_in_how(path: &str) -> How {
        descriptions()
            .unwrap()
            .into_iter()
            .find(|each| each.path == path)
            .unwrap_or_else(|| panic!("{path} is described"))
            .how
    }

    #[test]
    fn nfr6_the_request_focus_slot_follows_the_focus_behavior_property_of_view() {
        // View's metadata builder at 0x101000 loads a stray table, uses the type and the name
        // texts, calls the constructor 0x101300, then stores the property's table at 0x203000.
        // Its slot 1, GetValueAsString at 0x101500, calls the thunk 0x101600 first, which jumps
        // through slot 48 of the object's table under Control Flow Guard.
        let (builder, constructor, convert, as_string, thunk) =
            (0x101000, 0x101300, 0x101400, 0x101500, 0x101600);
        let (property, stray, guard) = (0x203000, 0x203100, 0x205000);
        let mut builder_code = lea(builder, 0, stray);
        builder_code.extend(lea(builder + 7, 1, 0x201000));
        builder_code.extend(lea(builder + 14, 2, 0x201100));
        builder_code.extend(call(builder + 21, constructor));
        builder_code.extend(lea(builder + 26, 0, property));
        builder_code.extend([0x48, 0x89, 0x01, 0xC3]);
        let as_string_code = code(
            as_string,
            &[
                Piece::Raw(&[0x48, 0x83, 0xEC, 0x28]),
                Piece::Call(thunk),
                Piece::Call(convert),
                Piece::Raw(&[0x48, 0x83, 0xC4, 0x28]),
                RET,
            ],
        );
        // mov rax, [rcx]; mov rax, [rax+180h]; jmp [rip+guard]
        let mut thunk_code = vec![0x48, 0x8B, 0x01, 0x48, 0x8B, 0x80, 0x80, 0x01, 0x00, 0x00];
        thunk_code.extend([0xFF, 0x25]);
        thunk_code.extend(((guard as i64 - (thunk as i64 + 16)) as i32).to_le_bytes());
        let mut ranges = vec![];
        let mut parts = vec![
            (0x201000, text("View::FocusBehavior")),
            (0x201100, text("FocusBehavior")),
            (property, table(&[convert, as_string, convert])),
            (stray, table(&[convert, convert])),
        ];
        for (at, body) in [
            (builder, builder_code),
            (constructor, vec![0xC3]),
            (convert, vec![0xC3]),
            (as_string, as_string_code),
        ] {
            ranges.push((at, at + body.len() as u32));
            parts.push((at, body));
        }
        parts.push((thunk, thunk_code));
        let bytes = module(&parts, &ranges);
        let pe = PeFile::parse(&bytes).unwrap();
        let descriptions = [
            describe(
                "_focus_behavior_property",
                How::TableAfterText {
                    texts: vec!["View::FocusBehavior".into()],
                    also: vec!["FocusBehavior".into()],
                },
            ),
            describe(
                "_focus_behavior_as_string",
                How::TableSlot {
                    table: "_focus_behavior_property".into(),
                    slot: 1,
                },
            ),
            describe(
                "_get_focus_behavior",
                from("_focus_behavior_as_string", vec![Step::FirstCallee(true)]),
            ),
            describe(
                "_get_focus_behavior_slot",
                How::VirtualSlot {
                    function: "_get_focus_behavior".into(),
                },
            ),
            describe(
                "app_window.request_focus_slot",
                How::SlotAdd {
                    slot: "_get_focus_behavior_slot".into(),
                    add: 1,
                },
            ),
            describe(
                "no_slot",
                How::VirtualSlot {
                    function: "_focus_behavior_as_string".into(),
                },
            ),
            describe(
                "not_held",
                How::TableAfterText {
                    texts: vec!["View::FocusBehavior".into()],
                    also: vec!["Visible".into()],
                },
            ),
        ];
        let found = find(&pe, &descriptions);
        assert_eq!(
            found.values["_focus_behavior_property"],
            u64::from(property)
        );
        assert_eq!(found.values["_get_focus_behavior"], u64::from(thunk));
        assert_eq!(found.values["_get_focus_behavior_slot"], 48);
        assert_eq!(found.values["app_window.request_focus_slot"], 49);
        assert!(found.not_found["no_slot"].starts_with("no slots"));
        assert!(found.not_found["not_held"].contains("none of the texts"));
    }

    #[test]
    fn nfr6_a_caller_is_taken_up_through_its_sole_callers_before_its_lead_is_read() {
        // The factory at 0x101000 uses the service name. Its getter at 0x101100 is called only by
        // 0x101300, which ten places call. A large function at 0x101200, which inlines another copy
        // of the getter, calls the factory too, and only 0x101400 calls it.
        let mut parts = vec![
            (0x101000, user(0x101000, 0x201000)),
            (0x101100, caller(0x101100, 0x101000)),
            (0x101200, caller(0x101200, 0x101000)),
            (0x101300, caller(0x101300, 0x101100)),
            (0x101400, caller(0x101400, 0x101200)),
            (0x201000, text("AutocompleteClassifier")),
        ];
        let mut ranges = vec![
            (0x101000, 0x101008),
            (0x101100, 0x10110e),
            (0x101200, 0x10120e),
            (0x101300, 0x10130e),
            (0x101400, 0x10140e),
        ];
        for index in 0..10u32 {
            let at = 0x102000 + index * 0x20;
            parts.push((at, caller(at, 0x101300)));
            ranges.push((at, at + 14));
        }
        let bytes = module(&parts, &ranges);
        let pe = PeFile::parse(&bytes).unwrap();
        let path = "suggest.classifier_for_profile";
        let with = |step: Step| {
            let how = trace(&["AutocompleteClassifier"], &[Step::SoleCaller(3), step]);
            find(&pe, &[describe(path, how)])
        };
        // Read as they are, the two callers are called once each.
        assert!(with(Step::MostCallersLead(10)).not_found[path].starts_with("no caller leads"));
        let above = |lead| Step::MostCallersLeadAbove { lead, sole: 3 };
        assert_eq!(with(above(10)).values[path], 0x101300);
        assert!(with(above(11)).not_found[path].starts_with("no caller leads by 11 times"));
    }

    /// One instruction of a test body: its bytes, or a direct call to a target.
    enum Laid {
        Code(&'static [u8]),
        Call(u32),
    }

    /// The instructions placed one after another from `start`, each with its address.
    fn laid(start: u32, code: &[Laid]) -> Vec<(u32, Vec<u8>)> {
        let mut at = start;
        let mut out = Vec::new();
        for each in code {
            let bytes = match each {
                Laid::Code(bytes) => bytes.to_vec(),
                Laid::Call(to) => call(at, *to),
            };
            let length = bytes.len() as u32;
            out.push((at, bytes));
            at += length;
        }
        out
    }

    /// The eight registers `AutocompleteClassifier::Classify` pushes before its stack frame.
    fn classify_pushes() -> Vec<Laid> {
        vec![
            Laid::Code(&[0x41, 0x57]),
            Laid::Code(&[0x41, 0x56]),
            Laid::Code(&[0x41, 0x55]),
            Laid::Code(&[0x41, 0x54]),
            Laid::Code(&[0x56]),
            Laid::Code(&[0x57]),
            Laid::Code(&[0x55]),
            Laid::Code(&[0x53]),
        ]
    }

    const MEMSET: u32 = 0x9000;
    const INPUT_NEW: u32 = 0x9100;
    const START: u32 = 0x9200;
    const DEFAULT_MATCH: u32 = 0x9300;
    const ASSIGN: u32 = 0x9400;
    const INPUT_DROP: u32 = 0x9500;

    /// `Classify` as Chrome 158 compiles it: the constructor takes the page second, and the
    /// result's address goes to `default_match`.
    fn classify_158(second_true: bool) -> Vec<(u32, Vec<u8>)> {
        let mut code = classify_pushes();
        code.extend([
            Laid::Code(&[0x48, 0x81, 0xEC, 0x68, 0x05, 0x00, 0x00]),
            Laid::Code(&[0x48, 0x89, 0xCE]),
            Laid::Code(&[0xB3, 0x01]),
            Laid::Code(&[0x88, 0x5E, 0x18]),
            Laid::Code(&[0x4C, 0x8D, 0xAC, 0x24, 0xE0, 0x00, 0x00, 0x00]),
            Laid::Code(&[0x41, 0xB8, 0x78, 0x04, 0x00, 0x00]),
            Laid::Code(&[0x4C, 0x89, 0xE9]),
            Laid::Code(&[0x31, 0xD2]),
            Laid::Call(MEMSET),
            Laid::Code(&[0x4C, 0x8B, 0x4E, 0x10]),
            Laid::Code(&[0x4C, 0x89, 0xE9]),
            Laid::Code(&[0x4C, 0x89, 0xF2]),
            Laid::Code(&[0x41, 0x89, 0xE8]),
            Laid::Call(INPUT_NEW),
            Laid::Code(&[0x41, 0x88, 0x9D, 0xB0, 0x01, 0x00, 0x00]),
            Laid::Code(&[0x8A, 0x44, 0x24, 0x3E]),
            Laid::Code(&[0x41, 0x88, 0x85, 0xB2, 0x01, 0x00, 0x00]),
            Laid::Code(&[0x8A, 0x44, 0x24, 0x3F]),
            Laid::Code(&[0x41, 0x88, 0x85, 0xB1, 0x01, 0x00, 0x00]),
        ]);
        if second_true {
            code.push(Laid::Code(&[0x41, 0x88, 0x9D, 0xB3, 0x01, 0x00, 0x00]));
        }
        code.extend([
            Laid::Code(&[0x48, 0x8B, 0x4E, 0x08]),
            Laid::Code(&[0x4C, 0x89, 0xEA]),
            Laid::Call(START),
            Laid::Code(&[0xB9, 0x48, 0x06, 0x00, 0x00]),
            Laid::Code(&[0x48, 0x03, 0x4E, 0x08]),
            Laid::Call(DEFAULT_MATCH),
            Laid::Code(&[0x48, 0x85, 0xC0]),
            Laid::Code(&[0x48, 0x8B, 0xBC, 0x24, 0xD8, 0x05, 0x00, 0x00]),
            Laid::Code(&[0x48, 0x89, 0xF9]),
            Laid::Code(&[0x48, 0x89, 0xC2]),
            Laid::Call(ASSIGN),
            Laid::Code(&[0x48, 0x8D, 0x8C, 0x24, 0xE0, 0x00, 0x00, 0x00]),
            Laid::Call(INPUT_DROP),
            Laid::Code(&[0x48, 0x81, 0xC4, 0x68, 0x05, 0x00, 0x00]),
            Laid::Code(&[0x5B]),
            Laid::Code(&[0xC3]),
        ]);
        laid(0x1000, &code)
    }

    #[test]
    fn fr12_classify_shows_the_classifier_the_input_and_the_result_it_reads() {
        let reads = classify_reads(&classify_158(true), START).unwrap();
        assert_eq!(
            reads,
            ClassifyReads {
                controller: 0x8,
                scheme_classifier: 0x10,
                input_new: INPUT_NEW,
                page_argument: 2,
                input_drop: INPUT_DROP,
                prevent_inline: 0x1B0,
                omit_asynchronous: 0x1B3,
                published_result: 0x648,
                match_assign: ASSIGN,
            }
        );
        // Without the second flag set to true, nothing is taken for either.
        let why = classify_reads(&classify_158(false), START).unwrap_err();
        assert!(why.starts_with("1 stores of true"), "{why}");
        // A body that never starts the controller gives nothing.
        let why = classify_reads(&classify_158(true), 0x9900).unwrap_err();
        assert!(why.starts_with("0 calls to start"), "{why}");
    }

    #[test]
    fn fr12_classify_with_a_cursor_and_an_inlined_default_match_is_read_the_same() {
        // As Chrome 156 compiles it: the constructor that takes a cursor position gets npos in
        // r8 and the scheme classifier on the stack, and the result's size is multiplied by the
        // size of a match right after Start.
        let mut code = classify_pushes();
        code.extend([
            Laid::Code(&[0x48, 0x81, 0xEC, 0x78, 0x05, 0x00, 0x00]),
            Laid::Code(&[0x48, 0x89, 0xCE]),
            Laid::Code(&[0x40, 0xB7, 0x01]),
            Laid::Code(&[0x4C, 0x8D, 0xAC, 0x24, 0xF0, 0x00, 0x00, 0x00]),
            Laid::Code(&[0x4C, 0x89, 0xE9]),
            Laid::Code(&[0x31, 0xD2]),
            Laid::Call(MEMSET),
            Laid::Code(&[0x48, 0x8B, 0x46, 0x10]),
            Laid::Code(&[0x48, 0x89, 0x44, 0x24, 0x20]),
            Laid::Code(&[0x4C, 0x89, 0xE9]),
            Laid::Code(&[0x48, 0x8B, 0x54, 0x24, 0x48]),
            Laid::Code(&[0x49, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF]),
            Laid::Code(&[0x41, 0x89, 0xE9]),
            Laid::Call(INPUT_NEW),
            Laid::Code(&[0x41, 0x88, 0xBD, 0xB0, 0x01, 0x00, 0x00]),
            Laid::Code(&[0x8A, 0x44, 0x24, 0x46]),
            Laid::Code(&[0x41, 0x88, 0x85, 0xB2, 0x01, 0x00, 0x00]),
            Laid::Code(&[0x41, 0x88, 0xBD, 0xB3, 0x01, 0x00, 0x00]),
            Laid::Code(&[0x48, 0x8B, 0x4E, 0x08]),
            Laid::Code(&[0x4C, 0x89, 0xEA]),
            Laid::Call(START),
            Laid::Code(&[0x48, 0x8B, 0x46, 0x08]),
            Laid::Code(&[
                0x48, 0x69, 0x88, 0x50, 0x06, 0x00, 0x00, 0xC0, 0x06, 0x00, 0x00,
            ]),
            Laid::Code(&[0x48, 0x85, 0xC9]),
            Laid::Code(&[0x48, 0x8D, 0x8C, 0x24, 0xF0, 0x00, 0x00, 0x00]),
            Laid::Call(INPUT_DROP),
            Laid::Code(&[0x48, 0x81, 0xC4, 0x78, 0x05, 0x00, 0x00]),
            Laid::Code(&[0x5B]),
            Laid::Code(&[0xC3]),
            Laid::Code(&[0x48, 0x8B, 0xBC, 0x24, 0xE8, 0x05, 0x00, 0x00]),
            Laid::Code(&[0x48, 0x89, 0xF9]),
            Laid::Call(ASSIGN),
        ]);
        let reads = classify_reads(&laid(0x1000, &code), START).unwrap();
        assert_eq!(reads.page_argument, 3);
        assert_eq!(reads.scheme_classifier, 0x10);
        assert_eq!(reads.controller, 0x8);
        assert_eq!(
            (reads.prevent_inline, reads.omit_asynchronous),
            (0x1B0, 0x1B3)
        );
        assert_eq!(reads.published_result, 0x648);
        assert_eq!(reads.input_drop, INPUT_DROP);
        assert_eq!(reads.match_assign, ASSIGN);
    }

    const STRING: u32 = 0x8000;
    const URL: u32 = 0x8100;
    const CLASSES: u32 = 0x8200;
    const MATCHES: u32 = 0x8300;
    const TILES: u32 = 0x8400;

    /// The copy assignment of `AutocompleteMatch`, with members addressed both as
    /// `lea rcx, [rsi + offset]` and as `mov ecx, offset; add rcx, rsi`.
    fn match_assign(shortcuts: bool) -> Vec<(u32, Vec<u8>)> {
        let mut code = vec![
            Laid::Code(&[0x56]),
            Laid::Code(&[0x57]),
            Laid::Code(&[0x48, 0x83, 0xEC, 0x28]),
            Laid::Code(&[0x48, 0x89, 0xCE]),
            Laid::Code(&[0x48, 0x89, 0xD7]),
            Laid::Code(&[0x48, 0x8D, 0x57, 0x18]),
            Laid::Code(&[0x48, 0x8D, 0x4E, 0x18]),
            Laid::Call(STRING),
            Laid::Code(&[0x48, 0x8D, 0x57, 0x30]),
            Laid::Code(&[0x48, 0x8D, 0x4E, 0x30]),
            Laid::Call(STRING),
            Laid::Code(&[0x8B, 0x47, 0x60]),
            Laid::Code(&[0x89, 0x46, 0x60]),
            Laid::Code(&[0x48, 0x8D, 0x57, 0x68]),
            Laid::Code(&[0x48, 0x8D, 0x4E, 0x68]),
            Laid::Call(URL),
            Laid::Code(&[0xB9, 0xA0, 0x02, 0x00, 0x00]),
            Laid::Code(&[0x48, 0x8D, 0x14, 0x0F]),
            Laid::Code(&[0x48, 0x01, 0xF1]),
            Laid::Call(STRING),
            Laid::Code(&[0x48, 0x8D, 0x8E, 0xB8, 0x02, 0x00, 0x00]),
            Laid::Code(&[0x48, 0x8B, 0x97, 0xB8, 0x02, 0x00, 0x00]),
            Laid::Call(CLASSES),
            Laid::Code(&[0xB9, 0xD0, 0x02, 0x00, 0x00]),
            Laid::Code(&[0x48, 0x8D, 0x14, 0x0F]),
            Laid::Code(&[0x48, 0x01, 0xF1]),
            Laid::Call(STRING),
            Laid::Code(&[0x48, 0x8D, 0x8E, 0xE8, 0x02, 0x00, 0x00]),
            Laid::Call(CLASSES),
        ];
        if shortcuts {
            code.extend([
                Laid::Code(&[0x48, 0x8D, 0x8E, 0x00, 0x03, 0x00, 0x00]),
                Laid::Call(STRING),
                Laid::Code(&[0x48, 0x8D, 0x8E, 0x18, 0x03, 0x00, 0x00]),
                Laid::Call(CLASSES),
            ]);
        }
        code.extend([
            Laid::Code(&[
                0x48, 0x69, 0x87, 0x28, 0x05, 0x00, 0x00, 0x98, 0x08, 0x00, 0x00,
            ]),
            Laid::Code(&[0x48, 0x8D, 0x8E, 0x20, 0x05, 0x00, 0x00]),
            Laid::Call(MATCHES),
            Laid::Code(&[
                0x48, 0x69, 0x87, 0x40, 0x05, 0x00, 0x00, 0x98, 0x00, 0x00, 0x00,
            ]),
            Laid::Code(&[0x48, 0x8D, 0x8E, 0x38, 0x05, 0x00, 0x00]),
            Laid::Call(TILES),
            Laid::Code(&[0xC3]),
        ]);
        laid(0x2000, &code)
    }

    #[test]
    fn fr12_the_match_copy_shows_where_a_match_keeps_what_the_list_shows() {
        let reads = match_assign_reads(&match_assign(true)).unwrap();
        assert_eq!(
            reads,
            MatchReads {
                destination: 0x68,
                contents: 0x2A0,
                description: 0x2D0,
                size: 0x898,
            }
        );
        // Without the third string and its classifications the run is not there.
        let why = match_assign_reads(&match_assign(false)).unwrap_err();
        assert!(why.starts_with("0 runs"), "{why}");
    }
}
