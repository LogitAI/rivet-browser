//! Rows Rivet makes on a person's own computer, for an installed browser build that has no
//! verified row.
//!
//! The row is made from the module file the browser loads and from nothing else: the finder
//! applies the checked-in descriptions to it, and `row_make` assembles what was found. No row is
//! downloaded and none is sent anywhere.
//!
//! A made row is not signed. It is kept in one folder of Rivet's own data, with the browser, the
//! version, a fingerprint of the module file it was made from and the name of the Rivet build that
//! made it. It is used only while all of these still fit: the launcher makes it again when the
//! module file or Rivet changed, and the runtime takes it only for a loaded module with the same
//! fingerprint. A build that could not get a row is kept the same way with the reason, so the
//! launcher does not spend a minute at every start to learn it again.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chrome_build::PeFile;
use crate::hold::{self, Version};
use crate::{row_find, row_make};

/// The format of a kept file.
pub const FORMAT: u64 = 1;
/// The name of this Rivet build as a maker of rows. The build script makes it from the sources a
/// made row depends on.
pub const MAKER: &str = env!("RIVET_ROW_MAKER");
/// How many builds of one browser keep their file. Older ones are removed.
const KEPT_BUILDS: usize = 4;
/// How much of a module file holds its headers.
const HEADERS: usize = 0x1000;
/// More than any kept file, so a wrong file is not read whole.
const LARGEST: u64 = 16 * 1024 * 1024;
/// A file that a stopped process left unfinished is removed after this long.
const UNFINISHED_KEEP_SECONDS: u64 = 24 * 60 * 60;

/// What tells one module file from another without reading all of it: the link time stamp, the
/// image size and the checksum of its headers. A loaded module shows the same three values in its
/// mapped headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub link_time: u32,
    pub image_size: u32,
    pub checksum: u32,
}

impl Fingerprint {
    /// Reads the fingerprint from the first bytes of a 64-bit module, as a file or as mapped.
    pub fn of_headers(headers: &[u8]) -> Option<Self> {
        let u32_at = |at: usize| -> Option<u32> {
            let bytes = headers.get(at..at.checked_add(4)?)?;
            Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        };
        if headers.get(..2)? != b"MZ" {
            return None;
        }
        let nt = u32_at(0x3c)? as usize;
        if headers.get(nt..nt.checked_add(4)?)? != b"PE\0\0" {
            return None;
        }
        let optional = nt.checked_add(24)?;
        if headers.get(optional..optional.checked_add(2)?)? != [0x0b_u8, 0x02] {
            return None;
        }
        Some(Self {
            link_time: u32_at(nt.checked_add(8)?)?,
            image_size: u32_at(optional.checked_add(56)?)?,
            checksum: u32_at(optional.checked_add(64)?)?,
        })
    }
}

/// One module file of an installed browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub path: PathBuf,
    pub version: Version,
    pub fingerprint: Fingerprint,
    pub file_size: u64,
}

impl Module {
    /// Measures the module file at `path`, whose version resource names `version`.
    pub fn read(path: &Path, version: Version) -> Option<Self> {
        use std::io::Read;
        let file = std::fs::File::open(path).ok()?;
        let file_size = file.metadata().ok()?.len();
        let mut headers = Vec::with_capacity(HEADERS);
        file.take(HEADERS as u64).read_to_end(&mut headers).ok()?;
        Some(Self {
            path: path.to_path_buf(),
            version,
            fingerprint: Fingerprint::of_headers(&headers)?,
            file_size,
        })
    }
}

/// A kept file: a made row, or why none could be made, with what it was made from and by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    pub format: u64,
    /// The Rivet build that made it.
    pub maker: String,
    pub browser: String,
    pub module: String,
    pub version: Version,
    pub fingerprint: Fingerprint,
    pub file_size: u64,
    /// When it was made, in seconds since the Unix epoch.
    pub made_at: u64,
    /// The row: `{frame, build, switched_off}`.
    #[serde(default)]
    pub row: Option<Value>,
    /// Why no row could be made of this module.
    #[serde(default)]
    pub failed: Option<String>,
}

/// The module a row is wanted for, and who asks.
#[derive(Debug, Clone, Copy)]
pub struct Wanted<'a> {
    /// The program that starts the browser, such as `chrome.exe`.
    pub executable: &'a str,
    pub version: Version,
    pub fingerprint: Fingerprint,
    /// The size of the module file, where the caller has the file. The runtime has the loaded
    /// module only and leaves it out.
    pub file_size: Option<u64>,
    /// The Rivet build that asks.
    pub maker: &'a str,
}

/// Whether a kept file is for exactly the wanted module and was made by the Rivet build that asks.
/// Every difference refuses it, and the reason says which.
pub fn check(stored: &Stored, wanted: &Wanted) -> Result<(), String> {
    if stored.format != FORMAT {
        return Err(format!("it has format {}, not {FORMAT}", stored.format));
    }
    if stored.maker != wanted.maker {
        return Err("another build of Rivet made it".to_owned());
    }
    let module =
        hold::module_of(wanted.executable).ok_or("Rivet does not integrate with this browser")?;
    if stored.browser != hold::display_name(wanted.executable)
        || !stored.module.eq_ignore_ascii_case(module)
    {
        return Err("it was made for another browser".to_owned());
    }
    if stored.version != wanted.version {
        return Err(format!(
            "it was made for version {}",
            hold::format_version(stored.version)
        ));
    }
    if stored.fingerprint != wanted.fingerprint
        || wanted
            .file_size
            .is_some_and(|size| size != stored.file_size)
    {
        return Err("it was made from another module file".to_owned());
    }
    match &stored.row {
        Some(row) => row_names(stored, row),
        None => Ok(()),
    }
}

/// Whether the row inside a kept file names the build the file says it is for. The runtime picks a
/// row by the names inside it, so a row for another build must not ride in this file.
fn row_names(stored: &Stored, row: &Value) -> Result<(), String> {
    let version = serde_json::json!(stored.version);
    let text = hold::format_version(stored.version);
    let (frame, build) = (&row["frame"], &row["build"]);
    let fits = frame["browser"] == stored.browser.as_str()
        && frame["module"] == stored.module.as_str()
        && frame["version"] == text.as_str()
        && build["browser"] == stored.browser.as_str()
        && build["module"] == stored.module.as_str()
        && build["version"] == version;
    if fits {
        Ok(())
    } else {
        Err("its row names another build".to_owned())
    }
}

/// What the store holds for a wanted module.
#[derive(Debug, Clone, PartialEq)]
pub enum Kept {
    /// Nothing was made for this version.
    Missing,
    /// A file is there but does not fit, and why. It is made again.
    Stale(String),
    /// A row that fits.
    Row(Value),
    /// No row could be made of exactly this module by this Rivet, and why.
    Failed(String),
}

/// The store below the current user's Rivet data.
pub fn default_store() -> Option<PathBuf> {
    rivet_core::paths::Layout::current().map(|layout| layout.local_rows())
}

fn browser_folder(store: &Path, executable: &str) -> PathBuf {
    store.join(hold::browser_key(executable))
}

/// The file of one build: `<store>\<browser>\<version>.json`.
pub fn row_file(store: &Path, executable: &str, version: Version) -> PathBuf {
    browser_folder(store, executable).join(format!("{}.json", hold::format_version(version)))
}

fn read_stored(path: &Path) -> Result<Stored, String> {
    let size = std::fs::metadata(path)
        .map_err(|error| error.to_string())?
        .len();
    if size > LARGEST {
        return Err("the file is too large to be a row".to_owned());
    }
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    serde_json::from_slice(&bytes).map_err(|error| format!("it is not a row file: {error}"))
}

/// Reads what `store` holds for a wanted module. Only this one file is read, and only a file that
/// passes `check` gives a row.
pub fn lookup(store: &Path, wanted: &Wanted) -> Kept {
    let path = row_file(store, wanted.executable, wanted.version);
    if !path.is_file() {
        return Kept::Missing;
    }
    let stored = match read_stored(&path) {
        Ok(stored) => stored,
        Err(why) => return Kept::Stale(why),
    };
    if let Err(why) = check(&stored, wanted) {
        return Kept::Stale(why);
    }
    match (stored.row, stored.failed) {
        (Some(row), _) => Kept::Row(row),
        (None, Some(reason)) => Kept::Failed(reason),
        (None, None) => Kept::Stale("it holds no row".to_owned()),
    }
}

/// The row the runtime may use for the module loaded in its process: the one in `store` for the
/// browser that `executable` starts, made by this Rivet from a module with the same version and
/// fingerprint. Anything else gives no row and says why.
pub fn row_for_loaded(
    store: &Path,
    executable: &str,
    version: Version,
    fingerprint: Fingerprint,
    maker: &str,
) -> Result<Value, String> {
    let wanted = Wanted {
        executable,
        version,
        fingerprint,
        file_size: None,
        maker,
    };
    match lookup(store, &wanted) {
        Kept::Row(row) => Ok(row),
        Kept::Missing => Err("none was made for this build".to_owned()),
        Kept::Stale(why) => Err(format!("the kept one does not fit: {why}")),
        Kept::Failed(reason) => Err(format!("none could be made: {reason}")),
    }
}

/// The files of one browser's folder that read as kept files, by the version in their name.
fn kept_files(store: &Path, executable: &str) -> Vec<(Version, PathBuf, Result<Stored, String>)> {
    let Ok(entries) = std::fs::read_dir(browser_folder(store, executable)) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let version = hold::parse_version(name.strip_suffix(".json")?)?;
            let path = entry.path();
            let stored = read_stored(&path);
            Some((version, path, stored))
        })
        .collect()
}

/// The builds of the browser that `executable` starts which have a row this Rivet made. The
/// launcher still compares the module file before it opens one, and the runtime the loaded module.
pub fn usable_versions(store: &Path, executable: &str, maker: &str) -> Vec<Version> {
    let Some(module) = hold::module_of(executable) else {
        return Vec::new();
    };
    let browser = hold::display_name(executable);
    kept_files(store, executable)
        .into_iter()
        .filter_map(|(version, _, stored)| {
            let stored = stored.ok()?;
            let fits = stored.format == FORMAT
                && stored.maker == maker
                && stored.browser == browser
                && stored.module.eq_ignore_ascii_case(module)
                && stored.version == version
                && stored
                    .row
                    .as_ref()
                    .is_some_and(|row| row_names(&stored, row).is_ok());
            fits.then_some(version)
        })
        .collect()
}

/// Writes a kept file under a temporary name first, so a reader never sees half of one.
pub fn write(store: &Path, executable: &str, stored: &Stored) -> Result<(), String> {
    let path = row_file(store, executable, stored.version);
    let folder = browser_folder(store, executable);
    std::fs::create_dir_all(&folder)
        .map_err(|error| format!("could not create {}: {error}", folder.display()))?;
    let mut unfinished = path.clone().into_os_string();
    unfinished.push(format!(".tmp-{}", std::process::id()));
    let unfinished = PathBuf::from(unfinished);
    let text = serde_json::to_vec(stored).map_err(|error| error.to_string())?;
    std::fs::write(&unfinished, text)
        .map_err(|error| format!("could not write {}: {error}", unfinished.display()))?;
    std::fs::rename(&unfinished, &path).map_err(|error| {
        let _ = std::fs::remove_file(&unfinished);
        format!("could not replace {}: {error}", path.display())
    })
}

/// Removes what one browser's folder no longer needs: files another Rivet build made, files that
/// do not read, unfinished files past a day and the files of all but the newest builds.
fn prune(store: &Path, executable: &str, maker: &str) {
    let mut current = Vec::new();
    for (version, path, stored) in kept_files(store, executable) {
        match stored {
            Ok(stored) if stored.maker == maker && stored.format == FORMAT => {
                current.push((version, path));
            }
            _ => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    current.sort();
    let extra = current.len().saturating_sub(KEPT_BUILDS);
    for (_, path) in current.into_iter().take(extra) {
        let _ = std::fs::remove_file(path);
    }
    let Ok(entries) = std::fs::read_dir(browser_folder(store, executable)) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|modified| {
                modified
                    .elapsed()
                    .is_ok_and(|age| age.as_secs() >= UNFINISHED_KEEP_SECONDS)
            });
        if old && entry.file_name().to_string_lossy().contains(".json.tmp-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Why a row was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub reason: String,
    /// Whether the same module and the same Rivet would fail the same way again. Such a failure is
    /// kept. A file that could not be read just now is tried again at the next start.
    pub lasting: bool,
}

impl Failure {
    fn lasting(reason: String) -> Self {
        Self {
            reason,
            lasting: true,
        }
    }

    fn passing(reason: String) -> Self {
        Self {
            reason,
            lasting: false,
        }
    }
}

/// Makes the row of one installed module from that file alone: the values the checked-in
/// descriptions find in it, assembled and then read again by their recipes.
pub fn make_from_file(executable: &str, module: &Module) -> Result<Value, Failure> {
    let name = hold::module_of(executable)
        .ok_or_else(|| Failure::lasting("Rivet does not integrate with this browser".to_owned()))?;
    let bytes = std::fs::read(&module.path).map_err(|error| {
        Failure::passing(format!("could not read {}: {error}", module.path.display()))
    })?;
    // An update may have replaced the file since it was measured. The row must be of the measured one.
    let headers = &bytes[..bytes.len().min(HEADERS)];
    if bytes.len() as u64 != module.file_size
        || Fingerprint::of_headers(headers) != Some(module.fingerprint)
    {
        return Err(Failure::passing(
            "the browser's module changed while it was read".to_owned(),
        ));
    }
    let identity = row_make::Identity {
        browser: hold::display_name(executable).to_owned(),
        module: name.to_owned(),
        version: module.version,
    };
    // The module is a build the finder has never read. If it stops on it, that is one more build
    // without a row, and the launch still decides what opens.
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        make_from_bytes(&identity, &bytes)
    }));
    match made {
        Ok(made) => made.map_err(Failure::lasting),
        Err(_) => Err(Failure::lasting(
            "the finder stopped while it read this build".to_owned(),
        )),
    }
}

/// The row of the module in `bytes`: what `chrome-builds row` makes of the same file.
fn make_from_bytes(identity: &row_make::Identity, bytes: &[u8]) -> Result<Value, String> {
    let descriptions = row_find::descriptions()?;
    let pe = PeFile::parse(bytes).ok_or("the module is not a 64-bit PE image")?;
    let found = row_find::find(&pe, &descriptions);
    let made = row_make::assemble(identity, &found, &pe)?;
    row_make::recheck(&made.row["build"], &pe)?;
    Ok(made.row)
}

/// What is done about one module before a window opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The build has a verified row, which wins. Nothing is made.
    Verified,
    /// A row made earlier fits.
    Reuse,
    /// No row can be made of this module, as an earlier try found.
    Refuse(String),
    /// A row is made now.
    Make,
}

/// Decides what is done about one module. This is the whole policy and touches nothing.
pub fn step(verified: bool, kept: &Kept) -> Step {
    if verified {
        return Step::Verified;
    }
    match kept {
        Kept::Row(_) => Step::Reuse,
        Kept::Failed(reason) => Step::Refuse(reason.clone()),
        Kept::Missing | Kept::Stale(_) => Step::Make,
    }
}

/// What a launch has for the build it is about to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Rivet does not integrate with the program, or its build cannot be read. Nothing is made, and
    /// the launch goes on as it always did.
    NotNeeded,
    /// The build has a verified row.
    Verified(Version),
    /// A row made earlier fits the module.
    Reused(Version),
    /// A row was made now, in this many seconds.
    Made { version: Version, seconds: u64 },
    /// The build has no row and none could be made. The launch falls back to a held build or
    /// refuses, and never opens a window without Rivet's surface.
    Unmade { version: Version, reason: String },
}

impl Outcome {
    /// Whether the build may open as installed.
    pub fn has_row(&self) -> bool {
        matches!(
            self,
            Self::Verified(_) | Self::Reused(_) | Self::Made { .. }
        )
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Makes sure one module has a row: keeps a verified or fitting one, and else makes it with `make`
/// and keeps the result in `store`. `note` is told what takes time, for the person who waits.
pub fn ensure_module(
    executable: &str,
    module: &Module,
    store: &Path,
    verified: &[Version],
    maker: &str,
    make: &dyn Fn(&str, &Module) -> Result<Value, Failure>,
    note: &mut dyn FnMut(&str),
) -> Outcome {
    let version = module.version;
    let wanted = Wanted {
        executable,
        version,
        fingerprint: module.fingerprint,
        file_size: Some(module.file_size),
        maker,
    };
    let build = format!(
        "{} {}",
        hold::display_name(executable),
        hold::format_version(version)
    );
    match step(verified.contains(&version), &lookup(store, &wanted)) {
        Step::Verified => Outcome::Verified(version),
        Step::Reuse => Outcome::Reused(version),
        Step::Refuse(reason) => Outcome::Unmade { version, reason },
        Step::Make => {
            note(&format!(
                "{build} is new to Rivet. Rivet is preparing it on this computer from the installed browser, which takes up to a minute."
            ));
            let started = std::time::Instant::now();
            let made = make(executable, module);
            let seconds = started.elapsed().as_secs();
            let keep = match &made {
                Ok(_) => true,
                Err(failure) => failure.lasting,
            };
            let stored = Stored {
                format: FORMAT,
                maker: maker.to_owned(),
                browser: hold::display_name(executable).to_owned(),
                module: hold::module_of(executable).unwrap_or_default().to_owned(),
                version,
                fingerprint: module.fingerprint,
                file_size: module.file_size,
                made_at: unix_now(),
                row: made.as_ref().ok().cloned(),
                failed: made.as_ref().err().map(|failure| failure.reason.clone()),
            };
            let saved = if keep {
                write(store, executable, &stored)
            } else {
                Ok(())
            };
            if !keep || saved.is_err() {
                // An older file of this version does not fit this module. Left in place it would
                // list the build as one with a row, which it has not.
                let _ = std::fs::remove_file(row_file(store, executable, version));
            }
            prune(store, executable, maker);
            match (made, saved) {
                (Ok(_), Ok(())) => {
                    note(&format!("{build} is ready after {seconds} s."));
                    Outcome::Made { version, seconds }
                }
                // A row that is not in the store cannot reach the runtime.
                (Ok(_), Err(error)) => {
                    note(&format!("Rivet could not keep the row of {build}: {error}"));
                    Outcome::Unmade {
                        version,
                        reason: error,
                    }
                }
                (Err(failure), _) => {
                    note(&format!(
                        "Rivet could not prepare {build}: {}",
                        failure.reason
                    ));
                    Outcome::Unmade {
                        version,
                        reason: failure.reason,
                    }
                }
            }
        }
    }
}

fn executable_of(browser: &Path) -> Option<&str> {
    let name = browser.file_name()?.to_str()?;
    hold::module_of(name).map(|_| name)
}

/// Makes sure the build that `browser` loads has a row before a window opens from it, making one
/// from the installed module when it has none.
pub fn ensure(browser: &Path, note: &mut dyn FnMut(&str)) -> Outcome {
    let (Some(store), Some(executable)) = (default_store(), executable_of(browser)) else {
        return Outcome::NotNeeded;
    };
    let Some((path, version)) = hold::installed_module(browser) else {
        return Outcome::NotNeeded;
    };
    ensure_at(executable, &path, version, &store, note)
}

/// Makes sure the builds beside `browser` have a row: the one it loads, and any newer one an
/// update placed there for the next start. An older build that an update left behind is not
/// opened again and gets none. Run in the background, so a later launch finds the rows ready.
pub fn ensure_all(browser: &Path, note: &mut dyn FnMut(&str)) -> Vec<Outcome> {
    let (Some(store), Some(executable)) = (default_store(), executable_of(browser)) else {
        return Vec::new();
    };
    let Some((_, loads)) = hold::installed_module(browser) else {
        return Vec::new();
    };
    let mut modules = wanted_modules(hold::modules_beside(browser), loads);
    modules.sort_by_key(|(_, version)| *version);
    modules
        .into_iter()
        .map(|(path, version)| ensure_at(executable, &path, version, &store, note))
        .collect()
}

/// The modules beside a browser that are worth a row: the one it loads and the newer ones.
fn wanted_modules(beside: Vec<(PathBuf, Version)>, loads: Version) -> Vec<(PathBuf, Version)> {
    beside
        .into_iter()
        .filter(|(_, version)| *version >= loads)
        .collect()
}

fn ensure_at(
    executable: &str,
    path: &Path,
    version: Version,
    store: &Path,
    note: &mut dyn FnMut(&str),
) -> Outcome {
    let verified = hold::verified_versions(executable);
    // A verified build needs nothing of its module file.
    if verified.contains(&version) {
        return Outcome::Verified(version);
    }
    let Some(module) = Module::read(path, version) else {
        return Outcome::Unmade {
            version,
            reason: format!("{} is not a module Rivet can read", path.display()),
        };
    };
    ensure_module(
        executable,
        &module,
        store,
        &verified,
        MAKER,
        &make_from_file,
        note,
    )
}

/// The version `ensure` would spend time making a row for, if any, so a caller with a window can
/// say so before it waits.
pub fn would_make(browser: &Path) -> Option<Version> {
    let (store, executable) = (default_store()?, executable_of(browser)?);
    let (path, version) = hold::installed_module(browser)?;
    if hold::verified_versions(executable).contains(&version) {
        return None;
    }
    let module = Module::read(&path, version)?;
    let wanted = Wanted {
        executable,
        version,
        fingerprint: module.fingerprint,
        file_size: Some(module.file_size),
        maker: MAKER,
    };
    (step(false, &lookup(&store, &wanted)) == Step::Make).then_some(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const VERSION: Version = [158, 0, 8200, 12];
    const PRINT: Fingerprint = Fingerprint {
        link_time: 0x6543_2100,
        image_size: 0x0f00_0000,
        checksum: 0x0123_4567,
    };

    fn store(name: &str) -> rivet_core::paths::TestDir {
        rivet_core::paths::TestDir::new(&format!("rivet-local-rows-{name}"))
    }

    fn module(version: Version, fingerprint: Fingerprint) -> Module {
        Module {
            path: PathBuf::from("chrome.dll"),
            version,
            fingerprint,
            file_size: 1000,
        }
    }

    /// A row that names a build, as `row_make::assemble` writes its names.
    fn row(browser: &str, module: &str, version: Version) -> Value {
        serde_json::json!({
            "frame": {
                "browser": browser,
                "module": module,
                "version": hold::format_version(version),
            },
            "build": { "browser": browser, "module": module, "version": version },
            "switched_off": [],
        })
    }

    fn stored(version: Version) -> Stored {
        Stored {
            format: FORMAT,
            maker: "this".to_owned(),
            browser: "Google Chrome".to_owned(),
            module: "chrome.dll".to_owned(),
            version,
            fingerprint: PRINT,
            file_size: 1000,
            made_at: 1,
            row: Some(row("Google Chrome", "chrome.dll", version)),
            failed: None,
        }
    }

    fn wanted(maker: &str) -> Wanted<'_> {
        Wanted {
            executable: "chrome.exe",
            version: VERSION,
            fingerprint: PRINT,
            file_size: Some(1000),
            maker,
        }
    }

    /// A maker that counts its calls and gives the row of the module it was asked for.
    fn counting(calls: &Cell<u32>) -> impl Fn(&str, &Module) -> Result<Value, Failure> + '_ {
        move |executable, module| {
            calls.set(calls.get() + 1);
            Ok(row(
                hold::display_name(executable),
                hold::module_of(executable).unwrap(),
                module.version,
            ))
        }
    }

    fn headers(link_time: u32, image_size: u32, checksum: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x200];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
        bytes[0x88..0x8c].copy_from_slice(&link_time.to_le_bytes());
        bytes[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes());
        bytes[0x98 + 56..0x98 + 60].copy_from_slice(&image_size.to_le_bytes());
        bytes[0x98 + 64..0x98 + 68].copy_from_slice(&checksum.to_le_bytes());
        bytes
    }

    #[test]
    fn nfr6_a_module_is_told_by_its_link_time_size_and_checksum() {
        let bytes = headers(0x6543_2100, 0x0f00_0000, 0x0123_4567);
        assert_eq!(Fingerprint::of_headers(&bytes), Some(PRINT));
        // Any of the three tells two modules apart.
        for other in [
            headers(0x6543_2101, 0x0f00_0000, 0x0123_4567),
            headers(0x6543_2100, 0x0f00_1000, 0x0123_4567),
            headers(0x6543_2100, 0x0f00_0000, 0x0123_4568),
        ] {
            assert_ne!(Fingerprint::of_headers(&other), Some(PRINT));
        }
        // Bytes that are no 64-bit module have no fingerprint, and short ones do not panic.
        assert_eq!(Fingerprint::of_headers(&[0u8; 0x200]), None);
        for length in 0..bytes.len() {
            let _ = Fingerprint::of_headers(&bytes[..length]);
        }
        let mut other_kind = bytes.clone();
        other_kind[0x98..0x9a].copy_from_slice(&0x10bu16.to_le_bytes());
        assert_eq!(Fingerprint::of_headers(&other_kind), None);
    }

    #[test]
    fn nfr6_a_module_file_is_measured_from_its_headers_and_size() {
        let dir = store("measure");
        let path = dir.join("chrome.dll");
        let mut bytes = headers(7, 0x2000, 9);
        bytes.resize(0x3000, 0);
        std::fs::write(&path, &bytes).unwrap();
        let module = Module::read(&path, VERSION).unwrap();
        assert_eq!(module.file_size, 0x3000);
        assert_eq!(
            module.fingerprint,
            Fingerprint {
                link_time: 7,
                image_size: 0x2000,
                checksum: 9
            }
        );
        std::fs::write(&path, b"not a module").unwrap();
        assert_eq!(Module::read(&path, VERSION), None);
        assert_eq!(Module::read(&dir.join("absent.dll"), VERSION), None);
    }

    #[test]
    fn nfr6_a_local_row_is_trusted_only_for_its_own_module_and_its_own_rivet() {
        let kept = stored(VERSION);
        assert_eq!(check(&kept, &wanted("this")), Ok(()));
        // The runtime has no file size, and the fingerprint alone must fit.
        let loaded = Wanted {
            file_size: None,
            ..wanted("this")
        };
        assert_eq!(check(&kept, &loaded), Ok(()));

        let refused = |wanted: Wanted| check(&kept, &wanted).unwrap_err();
        assert!(refused(wanted("another")).contains("another build of Rivet"));
        let other_print = Fingerprint {
            checksum: 1,
            ..PRINT
        };
        assert!(refused(Wanted {
            fingerprint: other_print,
            ..wanted("this")
        })
        .contains("another module file"));
        assert!(refused(Wanted {
            fingerprint: other_print,
            ..loaded
        })
        .contains("another module file"));
        assert!(refused(Wanted {
            file_size: Some(1001),
            ..wanted("this")
        })
        .contains("another module file"));
        assert!(refused(Wanted {
            version: [158, 0, 8200, 13],
            ..wanted("this")
        })
        .contains("158.0.8200.12"));
        // Brave keeps its UI in a `chrome.dll` too, and Chrome's row is not Brave's.
        assert!(refused(Wanted {
            executable: "brave.exe",
            ..wanted("this")
        })
        .contains("another browser"));
        assert!(refused(Wanted {
            executable: "msedge.exe",
            ..wanted("this")
        })
        .contains("another browser"));
        assert!(refused(Wanted {
            executable: "other.exe",
            ..wanted("this")
        })
        .contains("does not integrate"));

        let mut newer = stored(VERSION);
        newer.format = FORMAT + 1;
        assert!(check(&newer, &wanted("this")).is_err());
    }

    #[test]
    fn nfr6_a_file_that_carries_a_row_of_another_build_is_refused() {
        // The file says it is for the wanted build, but the row inside names another one.
        for inner in [
            row("Google Chrome", "chrome.dll", [156, 0, 8078, 74]),
            row("Brave", "chrome.dll", VERSION),
            row("Google Chrome", "msedge.dll", VERSION),
        ] {
            let mut kept = stored(VERSION);
            kept.row = Some(inner);
            assert_eq!(
                check(&kept, &wanted("this")).unwrap_err(),
                "its row names another build"
            );
        }
        let mut mixed = stored(VERSION);
        mixed.row.as_mut().unwrap()["build"]["version"] = serde_json::json!([156, 0, 8078, 74]);
        assert!(check(&mixed, &wanted("this")).is_err());
    }

    #[test]
    fn nfr6_the_runtime_takes_a_local_row_from_its_store_alone() {
        let dir = store("runtime");
        let own = dir.join("own");
        write(&own, "chrome.exe", &stored(VERSION)).unwrap();
        let ask = row_for_loaded;
        let row = ask(&own, "chrome.exe", VERSION, PRINT, "this").unwrap();
        assert_eq!(row["build"]["version"], serde_json::json!(VERSION));
        // The same file anywhere else is not in the store that was asked.
        let elsewhere = dir.join("elsewhere");
        assert!(ask(&elsewhere, "chrome.exe", VERSION, PRINT, "this")
            .unwrap_err()
            .contains("none was made"));
        // Another loaded module, another Rivet and another browser get nothing.
        let other = Fingerprint {
            link_time: 1,
            ..PRINT
        };
        assert!(ask(&own, "chrome.exe", VERSION, other, "this").is_err());
        assert!(ask(&own, "chrome.exe", VERSION, PRINT, "another").is_err());
        assert!(ask(&own, "brave.exe", VERSION, PRINT, "this").is_err());
        assert!(ask(&own, "chrome.exe", [158, 0, 8200, 13], PRINT, "this").is_err());
        // A file copied to another build's name still says which build it was made for.
        let copied = row_file(&own, "chrome.exe", [158, 0, 8200, 13]);
        std::fs::copy(row_file(&own, "chrome.exe", VERSION), &copied).unwrap();
        assert!(ask(&own, "chrome.exe", [158, 0, 8200, 13], PRINT, "this")
            .unwrap_err()
            .contains("does not fit"));
        // A file that is not a kept file gives no row.
        std::fs::write(row_file(&own, "chrome.exe", VERSION), "{}").unwrap();
        assert!(ask(&own, "chrome.exe", VERSION, PRINT, "this").is_err());
    }

    #[test]
    fn nfr6_a_made_row_is_reused_while_the_module_and_rivet_stay_the_same() {
        let dir = store("reuse");
        let calls = Cell::new(0);
        let make = counting(&calls);
        let mut notes = Vec::new();
        let mut ensure = |module: &Module, maker: &str| {
            ensure_module("chrome.exe", module, &dir, &[], maker, &make, &mut |note| {
                notes.push(note.to_owned())
            })
        };
        let first = module(VERSION, PRINT);
        assert!(matches!(
            ensure(&first, "this"),
            Outcome::Made {
                version: VERSION,
                ..
            }
        ));
        assert_eq!(ensure(&first, "this"), Outcome::Reused(VERSION));
        assert_eq!(ensure(&first, "this"), Outcome::Reused(VERSION));
        assert_eq!(calls.get(), 1, "a fitting row is not made again");

        // The same version from another module file is made again.
        let replaced = module(
            VERSION,
            Fingerprint {
                checksum: 2,
                ..PRINT
            },
        );
        assert!(matches!(ensure(&replaced, "this"), Outcome::Made { .. }));
        assert_eq!(calls.get(), 2);
        let grown = Module {
            file_size: 1001,
            ..replaced.clone()
        };
        assert!(matches!(ensure(&grown, "this"), Outcome::Made { .. }));
        assert_eq!(calls.get(), 3);
        // Another Rivet build makes its own.
        assert!(matches!(ensure(&grown, "another"), Outcome::Made { .. }));
        assert_eq!(calls.get(), 4);
        assert_eq!(ensure(&grown, "another"), Outcome::Reused(VERSION));
        // A person who waits is told before the work and after it.
        drop(ensure);
        assert_eq!(notes.len(), 8);
        assert!(notes[0].contains("Google Chrome 158.0.8200.12") && notes[0].contains("minute"));
        assert!(notes[1].contains("ready"));
    }

    #[test]
    fn nfr6_a_verified_row_wins_and_nothing_is_made() {
        let dir = store("verified");
        let calls = Cell::new(0);
        let outcome = ensure_module(
            "chrome.exe",
            &module(VERSION, PRINT),
            &dir,
            &[VERSION],
            "this",
            &counting(&calls),
            &mut |_| panic!("nothing takes time"),
        );
        assert_eq!(outcome, Outcome::Verified(VERSION));
        assert!(outcome.has_row());
        assert_eq!(calls.get(), 0);
        assert!(!row_file(&dir, "chrome.exe", VERSION).exists());
        // Even with a local row in the store, the verified one is the answer.
        write(&dir, "chrome.exe", &stored(VERSION)).unwrap();
        assert_eq!(step(true, &lookup(&dir, &wanted("this"))), Step::Verified);
    }

    #[test]
    fn nfr6_a_build_no_row_can_be_made_of_is_remembered_and_never_opens_as_installed() {
        let dir = store("failed");
        let calls = Cell::new(0);
        let failing = |_: &str, _: &Module| -> Result<Value, Failure> {
            calls.set(calls.get() + 1);
            Err(Failure::lasting(
                "the window needs values this build did not give".to_owned(),
            ))
        };
        let ensure = |module: &Module, make: &dyn Fn(&str, &Module) -> Result<Value, Failure>| {
            ensure_module("chrome.exe", module, &dir, &[], "this", make, &mut |_| {})
        };
        let first = module(VERSION, PRINT);
        let outcome = ensure(&first, &failing);
        assert!(
            matches!(&outcome, Outcome::Unmade { reason, .. } if reason.contains("did not give"))
        );
        assert!(!outcome.has_row());
        // The next start learns it from the store, without the minute of work.
        assert_eq!(ensure(&first, &failing), outcome);
        assert_eq!(calls.get(), 1);
        // Such a build is not listed as one with a row, so the launch policy holds or refuses it.
        assert!(usable_versions(&dir, "chrome.exe", "this").is_empty());
        assert_eq!(
            hold::decide(
                "chrome.exe",
                Some(VERSION),
                &usable_versions(&dir, "chrome.exe", "this"),
                &[],
                &hold::SavedClock::None,
                1
            ),
            hold::Decision::Refused(hold::Refusal::NoHeldBuild {
                browser: "Google Chrome".to_owned(),
                installed: VERSION
            })
        );
        // Another module file of the version is tried on its own.
        let replaced = module(
            VERSION,
            Fingerprint {
                link_time: 3,
                ..PRINT
            },
        );
        let made = Cell::new(0);
        assert!(matches!(
            ensure(&replaced, &counting(&made)),
            Outcome::Made { .. }
        ));
    }

    #[test]
    fn nfr6_a_module_that_could_not_be_read_is_tried_again_at_the_next_start() {
        let dir = store("passing");
        let calls = Cell::new(0);
        let unreadable = |_: &str, _: &Module| -> Result<Value, Failure> {
            calls.set(calls.get() + 1);
            Err(Failure::passing("could not read chrome.dll".to_owned()))
        };
        let first = module(VERSION, PRINT);
        for _ in 0..2 {
            let outcome = ensure_module(
                "chrome.exe",
                &first,
                &dir,
                &[],
                "this",
                &unreadable,
                &mut |_| {},
            );
            assert!(!outcome.has_row());
        }
        assert_eq!(calls.get(), 2);
        assert!(!row_file(&dir, "chrome.exe", VERSION).exists());
        // A row of the same version from another module file does not stay as if it fitted.
        write(&dir, "chrome.exe", &stored(VERSION)).unwrap();
        assert_eq!(usable_versions(&dir, "chrome.exe", "this"), vec![VERSION]);
        let replaced = module(
            VERSION,
            Fingerprint {
                checksum: 2,
                ..PRINT
            },
        );
        ensure_module(
            "chrome.exe",
            &replaced,
            &dir,
            &[],
            "this",
            &unreadable,
            &mut |_| {},
        );
        assert!(usable_versions(&dir, "chrome.exe", "this").is_empty());
    }

    #[test]
    fn nfr6_a_made_row_lets_the_installed_build_open_and_a_stale_one_does_not() {
        let dir = store("launch");
        let calls = Cell::new(0);
        ensure_module(
            "msedge.exe",
            &module(VERSION, PRINT),
            &dir,
            &[],
            "this",
            &counting(&calls),
            &mut |_| {},
        );
        let supported = usable_versions(&dir, "msedge.exe", "this");
        assert_eq!(supported, vec![VERSION]);
        assert_eq!(
            hold::decide(
                "msedge.exe",
                Some(VERSION),
                &supported,
                &[],
                &hold::SavedClock::None,
                1
            ),
            hold::Decision::Installed
        );
        // Each browser has its own rows, and a row of another Rivet build counts for nothing.
        assert!(usable_versions(&dir, "chrome.exe", "this").is_empty());
        assert!(usable_versions(&dir, "msedge.exe", "another").is_empty());
        assert!(usable_versions(&dir, "other.exe", "this").is_empty());
        // A file under another version's name is not a row of that version.
        std::fs::copy(
            row_file(&dir, "msedge.exe", VERSION),
            row_file(&dir, "msedge.exe", [159, 0, 1, 1]),
        )
        .unwrap();
        assert_eq!(usable_versions(&dir, "msedge.exe", "this"), vec![VERSION]);
    }

    #[test]
    fn nfr6_the_store_decides_between_reusing_refusing_and_making() {
        assert_eq!(step(false, &Kept::Missing), Step::Make);
        assert_eq!(step(false, &Kept::Stale("old".into())), Step::Make);
        assert_eq!(step(false, &Kept::Row(Value::Null)), Step::Reuse);
        assert_eq!(
            step(false, &Kept::Failed("why".into())),
            Step::Refuse("why".into())
        );
        for kept in [
            Kept::Missing,
            Kept::Stale("old".into()),
            Kept::Row(Value::Null),
            Kept::Failed("why".into()),
        ] {
            assert_eq!(step(true, &kept), Step::Verified);
        }
    }

    #[test]
    fn nfr6_the_store_keeps_the_newest_builds_of_this_rivet_only() {
        let dir = store("prune");
        let calls = Cell::new(0);
        let make = counting(&calls);
        // A row an older Rivet made, and a file that does not read.
        let mut old = stored([150, 0, 1, 1]);
        old.maker = "older".to_owned();
        write(&dir, "chrome.exe", &old).unwrap();
        std::fs::write(row_file(&dir, "chrome.exe", [151, 0, 1, 1]), "{").unwrap();
        for patch in 1..=6 {
            let version = [158, 0, 8200, patch];
            ensure_module(
                "chrome.exe",
                &module(version, PRINT),
                &dir,
                &[],
                "this",
                &make,
                &mut |_| {},
            );
        }
        let mut left = usable_versions(&dir, "chrome.exe", "this");
        left.sort();
        assert_eq!(
            left,
            [3, 4, 5, 6].map(|patch| [158, 0, 8200, patch]).to_vec()
        );
        assert!(!row_file(&dir, "chrome.exe", [150, 0, 1, 1]).exists());
        assert!(!row_file(&dir, "chrome.exe", [151, 0, 1, 1]).exists());
    }

    #[test]
    fn nfr6_a_program_rivet_does_not_integrate_with_needs_no_row() {
        let mut notes = 0;
        assert_eq!(
            ensure(Path::new(r"C:\Other\other.exe"), &mut |_| notes += 1),
            Outcome::NotNeeded
        );
        assert!(ensure_all(Path::new(r"C:\Other\other.exe"), &mut |_| notes += 1).is_empty());
        assert_eq!(would_make(Path::new(r"C:\Other\other.exe")), None);
        assert_eq!(notes, 0);
        assert!(!Outcome::NotNeeded.has_row());
    }

    #[test]
    fn nfr6_rows_are_made_ahead_for_the_loaded_build_and_newer_ones_only() {
        // An update that waits for the browser to close leaves its build beside the one in use,
        // and an older build may still lie there.
        let beside: Vec<(PathBuf, Version)> = vec![
            (PathBuf::from("old"), [157, 0, 4341, 60]),
            (PathBuf::from("in use"), [158, 0, 4370, 33]),
            (PathBuf::from("next"), [158, 0, 4370, 45]),
        ];
        let versions = |loads: Version| -> Vec<Version> {
            wanted_modules(beside.clone(), loads)
                .into_iter()
                .map(|(_, version)| version)
                .collect()
        };
        assert_eq!(
            versions([158, 0, 4370, 33]),
            [[158, 0, 4370, 33], [158, 0, 4370, 45]]
        );
        assert_eq!(versions([158, 0, 4370, 45]), [[158, 0, 4370, 45]]);
    }

    #[test]
    fn nfr6_this_build_of_rivet_has_a_name_as_a_maker() {
        let (version, hash) = MAKER.rsplit_once('-').expect("a version and a hash");
        assert!(!version.is_empty());
        assert_eq!(hash.len(), 16);
        assert!(hash.chars().all(|digit| digit.is_ascii_hexdigit()));
    }
}
