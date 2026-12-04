//! The data form of a supported-build row, and the signed table that carries such rows.
//!
//! A row is a tree of plain values, so the same row can live in this binary or arrive in a signed
//! file without reinstalling Rivet. Every row struct declares itself through `row_struct!`, which
//! keeps its reader and writer complete: a field added to a struct is carried with no other change,
//! and a row that lacks it is refused rather than filled with a guess.
//!
//! The written form tells the row generator what each value is. A `usize` is a `0x` string, because
//! only addresses, offsets and slots have that type. Colours and constants are plain numbers and
//! instruction bytes are bare hex, so neither can be taken for an address.

use rivet_platform_windows::chrome_build::ChromeBuild;
use rivet_platform_windows::signed_table;
#[cfg(test)]
use serde_json::json;
use serde_json::{Map, Value};

/// Why a row was refused, with the path of the value that was wrong.
pub type RowResult<T> = Result<T, String>;

pub trait RowValue: Sized {
    fn to_row(&self) -> Value;
    fn from_row(value: &Value) -> RowResult<Self>;
}

impl RowValue for usize {
    fn to_row(&self) -> Value {
        Value::String(format!("{self:#x}"))
    }
    fn from_row(value: &Value) -> RowResult<Self> {
        value
            .as_str()
            .and_then(|text| text.strip_prefix("0x"))
            .and_then(|digits| usize::from_str_radix(digits, 16).ok())
            .ok_or_else(|| format!("{value} is not an address"))
    }
}

macro_rules! row_number {
    ($($type:ty),*) => {$(
        impl RowValue for $type {
            fn to_row(&self) -> Value {
                serde_json::json!(*self)
            }
            fn from_row(value: &Value) -> RowResult<Self> {
                value
                    .as_i64()
                    .and_then(|number| <$type>::try_from(number).ok())
                    .ok_or_else(|| format!("{value} is not a {}", stringify!($type)))
            }
        }
    )*};
}
row_number!(i32, u32, u16);

impl RowValue for bool {
    fn to_row(&self) -> Value {
        Value::Bool(*self)
    }
    fn from_row(value: &Value) -> RowResult<Self> {
        value
            .as_bool()
            .ok_or_else(|| format!("{value} is not a flag"))
    }
}

impl RowValue for &'static str {
    fn to_row(&self) -> Value {
        Value::String((*self).to_owned())
    }
    fn from_row(value: &Value) -> RowResult<Self> {
        let text = value
            .as_str()
            .ok_or_else(|| format!("{value} is not text"))?;
        Ok(Box::leak(text.to_owned().into_boxed_str()))
    }
}

impl RowValue for &'static [u8] {
    fn to_row(&self) -> Value {
        Value::String(self.iter().map(|byte| format!("{byte:02x}")).collect())
    }
    fn from_row(value: &Value) -> RowResult<Self> {
        let text = value
            .as_str()
            .ok_or_else(|| format!("{value} is not bytes"))?;
        let bytes = rivet_platform_windows::chrome_build::hex(text)
            .ok_or_else(|| format!("{value} is not hex"))?;
        Ok(Box::leak(bytes.into_boxed_slice()))
    }
}

impl<T: RowValue + 'static> RowValue for &'static [T] {
    fn to_row(&self) -> Value {
        Value::Array(self.iter().map(RowValue::to_row).collect())
    }
    fn from_row(value: &Value) -> RowResult<Self> {
        let items = value
            .as_array()
            .ok_or_else(|| format!("{value} is not a list"))?;
        let items = items
            .iter()
            .map(T::from_row)
            .collect::<RowResult<Vec<_>>>()?;
        Ok(Box::leak(items.into_boxed_slice()))
    }
}

impl<T: RowValue> RowValue for Option<T> {
    fn to_row(&self) -> Value {
        self.as_ref().map_or(Value::Null, RowValue::to_row)
    }
    fn from_row(value: &Value) -> RowResult<Self> {
        if value.is_null() {
            Ok(None)
        } else {
            T::from_row(value).map(Some)
        }
    }
}

impl<T: RowValue, const N: usize> RowValue for [T; N] {
    fn to_row(&self) -> Value {
        Value::Array(self.iter().map(RowValue::to_row).collect())
    }
    fn from_row(value: &Value) -> RowResult<Self> {
        let items = value
            .as_array()
            .ok_or_else(|| format!("{value} is not a list"))?;
        let items = items
            .iter()
            .map(T::from_row)
            .collect::<RowResult<Vec<_>>>()?;
        items
            .try_into()
            .map_err(|_| format!("{value} does not hold {N} values"))
    }
}

macro_rules! row_tuple {
    ($($type:ident $index:tt),*) => {
        impl<$($type: RowValue),*> RowValue for ($($type,)*) {
            fn to_row(&self) -> Value {
                Value::Array(vec![$(self.$index.to_row()),*])
            }
            fn from_row(value: &Value) -> RowResult<Self> {
                let items = value.as_array().ok_or_else(|| format!("{value} is not a pair"))?;
                if items.len() != [$($index),*].len() {
                    return Err(format!("{value} has the wrong length"));
                }
                Ok(($($type::from_row(&items[$index])?,)*))
            }
        }
    };
}
row_tuple!(A 0, B 1);
row_tuple!(A 0, B 1, C 2);

/// Reads one named field of a row object, naming it in any error. A missing field reads as absent
/// when its type allows that, so a row signed before an optional part existed still applies.
pub fn field<T: RowValue>(object: &Map<String, Value>, name: &str) -> RowResult<T> {
    match object.get(name) {
        Some(value) => T::from_row(value).map_err(|error| format!("{name}: {error}")),
        None => T::from_row(&Value::Null).map_err(|_| format!("{name} is missing")),
    }
}

/// Declares a row struct, and how it becomes a row value and back.
macro_rules! row_struct {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $($(#[$field_meta:meta])* pub $field:ident: $type:ty,)*
        }
    ) => {
        $(#[$meta])*
        pub struct $name {
            $($(#[$field_meta])* pub $field: $type,)*
        }

        impl $crate::row_data::RowValue for $name {
            fn to_row(&self) -> serde_json::Value {
                let mut object = serde_json::Map::new();
                $(object.insert(
                    stringify!($field).to_owned(),
                    $crate::row_data::RowValue::to_row(&self.$field),
                );)*
                serde_json::Value::Object(object)
            }
            fn from_row(value: &serde_json::Value) -> $crate::row_data::RowResult<Self> {
                let object = value
                    .as_object()
                    .ok_or_else(|| format!("{} is not an object", stringify!($name)))?;
                Ok(Self {
                    $($field: $crate::row_data::field(object, stringify!($field))?,)*
                })
            }
        }
    };
}
pub(crate) use row_struct;

/// The rows of one table, and what happened to the ones left out.
#[derive(Default)]
pub struct TableRows {
    pub builds: Vec<&'static crate::builds::Build>,
    pub frames: Vec<ChromeBuild>,
    pub refused: Vec<String>,
}

/// Reads the rows of a table. A row this runtime cannot read is left out on its own, since the
/// rest of the table can still serve its browsers.
pub fn table_rows(table: &Value) -> TableRows {
    let mut rows = TableRows::default();
    for row in table["rows"].as_array().map_or(&[][..], Vec::as_slice) {
        let frame = serde_json::from_value::<ChromeBuild>(row["frame"].clone());
        let build = crate::builds::Build::from_row(&row["build"]);
        match (frame, build) {
            (Ok(frame), Ok(build)) => {
                rows.builds.push(Box::leak(Box::new(build)));
                rows.frames.push(frame);
            }
            (Err(error), _) => rows.refused.push(format!("frame: {error}")),
            (_, Err(error)) => rows.refused.push(error),
        }
    }
    rows
}

/// The rows of the signed table in `store`. Any failure leaves them out and says why, and the
/// caller goes on with the rows built into this binary. No key means no file is trusted.
pub fn signed_rows(store: &std::path::Path, key: Option<&str>) -> (TableRows, String) {
    let Some(key) = key else {
        return (
            TableRows::default(),
            "no table key in this build".to_owned(),
        );
    };
    match signed_table::read_store(store, key) {
        Ok(None) => (TableRows::default(), "no signed table applied".to_owned()),
        Err(error) => (
            TableRows::default(),
            format!("signed table refused: {error}"),
        ),
        Ok(Some(table)) => {
            let rows = table_rows(&table);
            let note = format!(
                "signed table {} with {} rows, {} refused {:?}",
                table["sequence"],
                rows.builds.len(),
                rows.refused.len(),
                rows.refused
            );
            (rows, note)
        }
    }
}

/// The module loaded in this process, as the browser that `executable` starts.
pub struct LoadedModule<'a> {
    pub executable: &'a str,
    pub version: [u16; 4],
    pub fingerprint: rivet_platform_windows::local_rows::Fingerprint,
}

/// The row Rivet made on this computer for the loaded module, from `store`. Such a row is not
/// signed, so it is taken only from Rivet's own folder of made rows, only when it was made by
/// `maker`, the Rivet build this runtime belongs to, and only for a module with the loaded one's
/// version and fingerprint. Any failure leaves it out and says why.
pub fn local_rows(
    store: &std::path::Path,
    loaded: &LoadedModule,
    maker: &str,
) -> (TableRows, String) {
    use rivet_platform_windows::{hold, local_rows};
    let row = match local_rows::row_for_loaded(
        store,
        loaded.executable,
        loaded.version,
        loaded.fingerprint,
        maker,
    ) {
        Ok(row) => row,
        Err(why) => return (TableRows::default(), format!("no local row: {why}")),
    };
    let rows = table_rows(&serde_json::json!({ "rows": [row] }));
    // The row must read as the loaded build, whatever the file around it said.
    let fits = rows.builds.len() == 1
        && rows.builds[0].version == loaded.version
        && hold::module_of(loaded.executable)
            .is_some_and(|module| rows.builds[0].module.eq_ignore_ascii_case(module));
    if fits {
        (rows, "a row made on this computer".to_owned())
    } else {
        (
            TableRows::default(),
            format!("local row refused {:?}", rows.refused),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builds;
    use rivet_platform_windows::chrome_build;

    fn frame() -> Value {
        serde_json::to_value(chrome_build::builds(chrome_build::TABLE).remove(0)).unwrap()
    }

    /// A signed table holding one row: Chrome's, marked so it can be told from the compiled one.
    fn signed_table_with_row(
        folder: &str,
    ) -> (std::path::PathBuf, String, rivet_core::paths::TestDir) {
        let (private, public) = signed_table::generate_key().unwrap();
        let mut row = builds::CHROME_156_74.to_row();
        row["toolbar"]["skip"] = json!("signed");
        let payload =
            json!({"schema": 1, "sequence": 5, "rows": [{"frame": frame(), "build": row}]});
        let file = signed_table::sign(&private, payload.to_string().as_bytes()).unwrap();
        let root = rivet_core::paths::TestDir::new(&format!("rivet-rows-{folder}"));
        let store = signed_table::store_path(&root);
        signed_table::install(&store, &public, &file).unwrap();
        (store, public, root)
    }

    #[test]
    fn nfr6_a_signed_row_applies_without_reinstalling() {
        let (store, public, _dir) = signed_table_with_row("good");
        let (rows, note) = signed_rows(&store, Some(&public));
        assert_eq!(rows.builds.len(), 1, "{note}");
        assert_eq!(rows.builds[0].toolbar.skip, "signed");
        assert_eq!(rows.frames.len(), 1);
        assert!(note.starts_with("signed table 5"), "{note}");
    }

    #[test]
    fn nfr6_a_table_whose_signature_fails_gives_no_rows() {
        let (store, public, _dir) = signed_table_with_row("tampered");
        let mut file = std::fs::read(&store).unwrap();
        let at = file.len() - 3;
        file[at] ^= 1;
        std::fs::write(&store, &file).unwrap();
        let (rows, note) = signed_rows(&store, Some(&public));
        assert!(rows.builds.is_empty());
        assert!(note.contains("refused"), "{note}");
    }

    #[test]
    fn nfr6_a_build_without_a_key_trusts_no_file() {
        let (store, _, _dir) = signed_table_with_row("nokey");
        let (rows, note) = signed_rows(&store, None);
        assert!(rows.builds.is_empty());
        assert_eq!(note, "no table key in this build");
    }

    #[test]
    fn nfr6_a_row_signed_before_the_app_window_part_still_applies() {
        let mut row = builds::BRAVE_63.to_row();
        row.as_object_mut().unwrap().remove("app_window");
        let build = builds::Build::from_row(&row).expect("a missing optional part reads as absent");
        assert!(build.app_window.is_none());
        // A required value that is missing still refuses the row.
        row["toolbar"].as_object_mut().unwrap().remove("get_color");
        assert!(builds::Build::from_row(&row)
            .err()
            .unwrap()
            .contains("get_color is missing"));
    }

    #[test]
    fn nfr6_a_row_this_runtime_cannot_read_does_not_lose_the_others() {
        let mut bad = builds::CHROME.to_row();
        bad["toolbar"].as_object_mut().unwrap().remove("get_color");
        let table = json!({"rows": [
            {"frame": frame(), "build": bad},
            {"frame": frame(), "build": builds::CHROME_156_74.to_row()},
        ]});
        let rows = table_rows(&table);
        assert_eq!(rows.builds.len(), 1);
        assert_eq!(rows.refused, ["toolbar: get_color is missing"]);
    }

    #[test]
    fn nfr6_signed_rows_come_before_every_other_row() {
        let (store, public, _dir) = signed_table_with_row("order");
        let (rows, _) = signed_rows(&store, Some(&public));
        let signed = rows.builds[0];
        let order = builds::in_order(rows.builds, builds::compiled());
        assert!(std::ptr::eq(order[0], signed));
        assert_eq!(order.len(), builds::compiled().len() + 1);
    }

    #[test]
    fn nfr6_a_signed_row_with_fewer_parts_never_replaces_the_shipped_row() {
        let shipped = &builds::CHROME_157_38;
        assert!(shipped.omnibox.is_some());
        // A row of the same build from an older generator, without the address bar functions.
        let mut older = shipped.to_row();
        older.as_object_mut().unwrap().remove("omnibox");
        let older: &'static builds::Build =
            Box::leak(Box::new(builds::Build::from_row(&older).unwrap()));
        assert!(older.omnibox.is_none());
        let order = builds::in_order(vec![older], builds::compiled());
        assert!(!order.iter().any(|row| std::ptr::eq(*row, older)));
        let first = order
            .iter()
            .find(|row| row.browser == shipped.browser && row.version == shipped.version)
            .unwrap();
        assert!(first.omnibox.is_some());
        // The security chip's own part does not make up for the address bar functions, which
        // hold the chip's functions as well.
        let mut chip_only = shipped.to_row();
        chip_only.as_object_mut().unwrap().remove("omnibox");
        chip_only["page_info"] = json!({
            "security_level": ["0x1000", "5657"],
            "show_dialog": ["0x2000", "4157"],
        });
        let chip_only: &'static builds::Build =
            Box::leak(Box::new(builds::Build::from_row(&chip_only).unwrap()));
        assert_eq!(chip_only.page_info.unwrap().show_dialog.0, 0x2000);
        assert!(!builds::in_order(vec![chip_only], builds::compiled())
            .iter()
            .any(|row| std::ptr::eq(*row, chip_only)));
        // A row with the suggestions' and the chip's own parts has as many parts, and comes first.
        let mut own = shipped.to_row();
        own.as_object_mut().unwrap().remove("omnibox");
        own["page_info"] = json!({
            "security_level": ["0x1000", "5657"],
            "show_dialog": ["0x2000", "4157"],
        });
        own["suggest"] = json!({
            "browser_context": ["0x3000", "5657"],
            "classifier_for_profile": ["0x3100", "5657"],
            "classifier_controller": "0x8",
            "classifier_scheme": "0x10",
            "input_new": ["0x3200", "5657"],
            "input_page_argument": "0x2",
            "input_drop": ["0x3300", "5657"],
            "input_prevent_inline": "0x1b0",
            "input_omit_asynchronous": "0x1b3",
            "start": ["0x3400", "5657"],
            "controller_published_result": "0x648",
            "match_size": "0x690",
            "match_destination": "0x68",
            "match_contents": "0x2a0",
            "match_description": "0x2d0",
        });
        let own: &'static builds::Build =
            Box::leak(Box::new(builds::Build::from_row(&own).unwrap()));
        assert_eq!(own.suggest.unwrap().input_page_argument, 2);
        assert!(std::ptr::eq(
            builds::in_order(vec![own], builds::compiled())[0],
            own
        ));
        // A signed row with as many parts still comes first.
        let same: &'static builds::Build = Box::leak(Box::new(
            builds::Build::from_row(&shipped.to_row()).unwrap(),
        ));
        assert!(std::ptr::eq(
            builds::in_order(vec![same], builds::compiled())[0],
            same
        ));
    }

    #[test]
    fn nfr6_the_checked_in_table_is_valid_and_every_row_reads() {
        let table = signed_table::parse(builds::CHECKED_IN.as_bytes()).unwrap();
        assert!(table_rows(&table).refused.is_empty());
    }

    #[test]
    fn nfr6_every_compiled_row_survives_the_data_form() {
        for build in builds::compiled() {
            let row = build.to_row();
            let read = builds::Build::from_row(&row)
                .unwrap_or_else(|error| panic!("{} {:?}: {error}", build.browser, build.version));
            assert_eq!(read.to_row(), row, "{} {:?}", build.browser, build.version);
            assert_eq!(read.version, build.version);
            assert_eq!(read.toolbar.get_color, build.toolbar.get_color);
            assert_eq!(
                read.layout.on_paint_prologue,
                build.layout.on_paint_prologue
            );
            assert_eq!(read.layout.caption_ink_ids, build.layout.caption_ink_ids);
        }
    }

    #[test]
    fn nfr6_a_row_without_a_field_is_refused_and_named() {
        let mut row = builds::CHROME.to_row();
        row["toolbar"].as_object_mut().unwrap().remove("get_color");
        let error = match builds::Build::from_row(&row) {
            Err(error) => error,
            Ok(_) => panic!("a row with no colour getter was accepted"),
        };
        assert_eq!(error, "toolbar: get_color is missing");
    }

    #[test]
    fn nfr6_a_row_without_window_offsets_is_not_blocked() {
        // The window's views and widget are found by class name and the view tree, so a row made
        // without these values still reads, and has none of them.
        let mut row = builds::CHROME.to_row();
        for (part, key) in [
            ("layout", "frame_browser_window_offset"),
            ("layout", "view_bounds_offset"),
            ("toolbar", "get_widget_slot"),
            ("toolbar", "widget_for_window"),
        ] {
            row[part].as_object_mut().unwrap().remove(key);
        }
        let build = builds::Build::from_row(&row).expect("a row without window offsets reads");
        assert_eq!(build.layout.frame_browser_window_offset, None);
        assert_eq!(build.layout.view_bounds_offset, None);
        assert_eq!(build.toolbar.get_widget_slot, None);
        assert_eq!(build.toolbar.widget_for_window, None);
        // Before the view walk has run, such a row knows no view fields yet, and no layout reads a
        // view's bounds by a guessed offset.
        assert_eq!(crate::features::app_window::view_fields(&build), None);
    }

    #[test]
    fn nfr6_a_row_without_the_tab_getters_is_not_blocked() {
        // The browser, its tab strip model and the active page are learned from the window's live
        // objects, and the tabs are counted with GetWebContentsAt, so a row may leave these out.
        let mut row = builds::CHROME.to_row();
        for (part, key) in [
            ("tabs", "browser_in_view"),
            ("tabs", "get_tab_model"),
            ("tabs", "tab_count"),
            ("tabs", "active_web_contents"),
            ("navigation", "active_web_contents"),
            ("side_panel", "browser_offset"),
        ] {
            row[part].as_object_mut().unwrap().remove(key);
        }
        let build = builds::Build::from_row(&row).expect("a row without the tab getters reads");
        assert_eq!(build.tabs.browser_in_view, None);
        assert_eq!(build.tabs.get_tab_model, None);
        assert_eq!(build.tabs.tab_count, None);
        assert_eq!(build.tabs.active_web_contents, None);
        assert_eq!(build.navigation.active_web_contents, None);
        assert_eq!(build.side_panel.browser_offset, None);
        // A row that has them keeps them, written as addresses.
        assert_eq!(
            builds::CHROME.to_row()["tabs"]["get_tab_model"]
                .as_str()
                .map(|text| &text[..2]),
            Some("0x")
        );
    }

    #[test]
    fn nfr6_a_row_without_the_frame_table_or_hwnd_for_view_is_not_blocked() {
        // The frame view's class table is read from the window's live frame view and a view's
        // window is told by its widget, so a row and its frame entry may leave them out.
        let mut row = builds::EDGE.to_row();
        row["layout"]
            .as_object_mut()
            .unwrap()
            .remove("frame_vtable");
        let build = builds::Build::from_row(&row).expect("a row without the frame table reads");
        assert_eq!(build.layout.frame_vtable, None);
        let mut frame = frame();
        for key in [
            "frame_view_vtable",
            "hwnd_for_view",
            "hwnd_for_view_prologue",
        ] {
            frame.as_object_mut().unwrap().remove(key);
        }
        let rows = table_rows(&json!({"rows": [{"frame": frame, "build": row}]}));
        assert!(rows.refused.is_empty(), "{:?}", rows.refused);
        assert_eq!(rows.frames[0].frame_view_vtable, None);
        assert_eq!(rows.frames[0].hwnd_for_view, None);
    }

    /// Code that gives each function bytes made from its address, in the form a made row writes.
    struct MadeCode;

    impl rivet_platform_windows::row_make::Code for MadeCode {
        fn bytes(
            &self,
            rva: u32,
            _how: rivet_platform_windows::row_make::Bytes,
        ) -> Result<Vec<u8>, String> {
            let mut bytes = vec![0x56, 0x57];
            bytes.extend(rva.to_le_bytes());
            Ok(bytes)
        }
    }

    /// What the finder might find in one build: with `all`, every value a description could read;
    /// else only the values without a switch, as on a build whose features are not described yet.
    fn found_in_one_build(all: bool) -> rivet_platform_windows::row_find::Found {
        use rivet_platform_windows::{row_features, row_make};
        let mut found = rivet_platform_windows::row_find::Found::default();
        let mut next = 0x0100_0000u64;
        for field in row_make::FIELDS {
            let findable = matches!(
                field.kind,
                row_make::Kind::Address
                    | row_make::Kind::Value
                    | row_make::Kind::Optional
                    | row_make::Kind::Function(_)
            );
            let wanted = findable && (all || row_features::feature_of(field.path).is_none());
            if wanted {
                let value = match field.kind {
                    row_make::Kind::Value => 0x58,
                    _ => next,
                };
                found.values.insert(field.path.to_owned(), value);
                next += 0x100;
            }
        }
        found.values.insert("frame.client_view_slot".into(), 0x73);
        found
            .values
            .insert("frame.client_view_bounds".into(), 0x0300_0000);
        found
    }

    /// Every path of a row's objects, down to a value that is not an object.
    fn paths(value: &Value, prefix: &str, out: &mut Vec<String>) {
        match value.as_object() {
            Some(object) if !object.is_empty() => {
                for (key, item) in object {
                    let path = match prefix {
                        "" => key.clone(),
                        _ => format!("{prefix}.{key}"),
                    };
                    paths(item, &path, out);
                }
            }
            _ => out.push(prefix.to_owned()),
        }
    }

    #[test]
    fn nfr6_a_row_made_from_one_build_alone_reads_in_this_runtime() {
        use rivet_platform_windows::{row_features, row_make};
        let identity = row_make::Identity {
            browser: "Microsoft Edge".into(),
            module: "msedge.dll".into(),
            version: [157, 0, 4341, 60],
        };
        for all in [false, true] {
            let made = row_make::assemble(&identity, &found_in_one_build(all), &MadeCode)
                .unwrap_or_else(|error| panic!("all {all}: {error}"));
            let rows = table_rows(&json!({"rows": [made.row.clone()]}));
            assert!(rows.refused.is_empty(), "all {all}: {:?}", rows.refused);
            let build = rows.builds[0];
            assert_eq!(build.version, [157, 0, 4341, 60]);
            assert_eq!(rows.frames[0].version, "157.0.4341.60");
            assert_eq!(rows.frames[0].client_view_slot, 0x73);
            assert!(build.navigation.supported && build.tabs.supported);
            // No description reads these facts of a build yet, so their features are off.
            assert!(!build.split.supported);
            assert!(!build.side_panel.supported);
            assert!(!build.layout.provider_verified);
            assert!(build.toolbar.dev.colours.is_empty());
            // The second page view is always there, and a Rivet window can place its pages.
            let part = build
                .app_window
                .as_ref()
                .expect("a made row has the page view");
            assert!(crate::features::app_window::parts_off(part, &[]).is_some());
            assert_eq!(part.web_view_size, 0x58);
            assert_eq!(build.tabs.new_tab_prologue.len(), 6);
            assert!(!build.tabs.new_tab_takes_address);
            // The suggestions use the browser's own autocomplete, so the older part is not made.
            assert!(build.omnibox.is_none(), "all {all}");
            assert_eq!(build.suggest.is_some(), all);
            assert_eq!(build.page_info.is_some(), all);
            assert_eq!(build.page_tools.is_some(), all);
            assert_eq!(build.bubble_anchor.is_some(), all);
            assert_eq!(part.detach.is_some(), all);
            assert_eq!(part.feature_impl.is_some(), all);
            assert_eq!(part.request_focus.is_some(), all);
            assert_eq!(build.tabs.groups, all);
            if !all {
                // Without a window feature function, a new tab still stays in the app window: the
                // command turns the window's type, at the place public source gives.
                assert_eq!(
                    crate::features::app_window::parts_absent(part),
                    vec![
                        crate::features::app_window::Part::TabMoves,
                        crate::features::app_window::Part::PageFocus
                    ],
                    "the optional app window parts are off"
                );
            }
            assert_eq!(
                part.new_tab_type.as_ref().map(|turn| turn.browser_type),
                Some(0x10)
            );
            // The made row names every field this runtime reads, and no other, but the values
            // the runtime finds in the browser's memory.
            let read_again = build.to_row();
            let mut want = Vec::new();
            paths(&read_again, "", &mut want);
            let mut made_paths = Vec::new();
            paths(&made.row["build"], "", &mut made_paths);
            for path in &want {
                if !made_paths.contains(path)
                    && !row_features::is_reflected(path)
                    && row_features::left_out_why(&made.row["build"], path).is_none()
                {
                    panic!("all {all}: the made row has no {path}");
                }
            }
            for path in &made_paths {
                assert!(
                    want.contains(path),
                    "all {all}: {path} is no field of a row"
                );
            }
        }
    }

    #[test]
    fn nfr6_a_row_made_on_this_computer_is_read_only_for_its_own_module_and_rivet() {
        use rivet_platform_windows::{local_rows, row_make};
        let version = [158, 0, 4400, 12];
        let identity = row_make::Identity {
            browser: "Microsoft Edge".into(),
            module: "msedge.dll".into(),
            version,
        };
        let made = row_make::assemble(&identity, &found_in_one_build(true), &MadeCode).unwrap();
        let fingerprint = local_rows::Fingerprint {
            link_time: 0x6543_2100,
            image_size: 0x0f00_0000,
            checksum: 0x0123_4567,
        };
        let stored = local_rows::Stored {
            format: local_rows::FORMAT,
            maker: "this".into(),
            browser: identity.browser.clone(),
            module: identity.module.clone(),
            version,
            fingerprint,
            file_size: 1000,
            made_at: 1,
            row: Some(made.row.clone()),
            failed: None,
        };
        let root = rivet_core::paths::TestDir::new("rivet-rows-local");
        let store = root.join("local");
        local_rows::write(&store, "msedge.exe", &stored).unwrap();
        let loaded = LoadedModule {
            executable: "msedge.exe",
            version,
            fingerprint,
        };
        let (rows, note) = local_rows(&store, &loaded, "this");
        assert_eq!(rows.builds.len(), 1, "{note}");
        assert_eq!(rows.builds[0].version, version);
        assert_eq!(rows.frames[0].version, "158.0.4400.12");
        assert_eq!(note, "a row made on this computer");

        let refused = |store: &std::path::Path, loaded: &LoadedModule, maker: &str| {
            let (rows, note) = local_rows(store, loaded, maker);
            assert!(rows.builds.is_empty() && rows.frames.is_empty(), "{note}");
            note
        };
        // Another module of the same version: an update, or a file someone put in its place.
        let other_module = LoadedModule {
            fingerprint: local_rows::Fingerprint {
                link_time: 0x6543_2101,
                ..fingerprint
            },
            ..loaded
        };
        assert!(refused(&store, &other_module, "this").contains("another module file"));
        // Another build of Rivet, another version, another browser and another folder.
        assert!(refused(&store, &loaded, "another").contains("another build of Rivet"));
        let other_version = LoadedModule {
            version: [158, 0, 4400, 13],
            ..loaded
        };
        assert!(refused(&store, &other_version, "this").contains("none was made"));
        let other_browser = LoadedModule {
            executable: "chrome.exe",
            ..loaded
        };
        assert!(refused(&store, &other_browser, "this").contains("none was made"));
        assert!(refused(&root.join("elsewhere"), &loaded, "this").contains("none was made"));
        // A file whose row names another build than the file says is not read.
        let mut swapped = stored.clone();
        swapped.version = [158, 0, 4400, 13];
        local_rows::write(&store, "msedge.exe", &swapped).unwrap();
        assert!(refused(&store, &other_version, "this").contains("names another build"));
    }

    #[test]
    fn nfr6_a_row_made_on_this_computer_comes_after_every_verified_row() {
        // The rows are tried in order, so a verified row of the same build is the one that is used.
        let local: &'static builds::Build = Box::leak(Box::new(
            builds::Build::from_row(&builds::CHROME_157_38.to_row()).unwrap(),
        ));
        let mut order = builds::in_order(Vec::new(), builds::compiled());
        order.push(local);
        let first = order
            .iter()
            .position(|row| {
                row.browser == local.browser
                    && row.module == local.module
                    && row.version == local.version
            })
            .unwrap();
        assert!(std::ptr::eq(order[first], &builds::CHROME_157_38));
        assert!(std::ptr::eq(*order.last().unwrap(), local));
    }

    #[test]
    fn nfr6_a_field_this_runtime_does_not_know_is_ignored() {
        // A table written for a newer runtime still serves this one.
        let mut row = builds::CHROME.to_row();
        row["toolbar"]["added_later"] = json!("0x1234");
        assert!(builds::Build::from_row(&row).is_ok());
        // So does a row from an older generator, with values no runtime reads any more.
        row["toolbar"]["get_color_bytes"] = json!("41574156");
        row["layout"]["top_inset_adjust"] = json!(-12);
        row["split"]["view_size"] = json!("0x1d0");
        assert!(builds::Build::from_row(&row).is_ok());
    }

    #[test]
    fn nfr6_written_values_tell_addresses_from_colours_and_bytes() {
        let row = builds::CHROME.to_row();
        assert_eq!(
            row["toolbar"]["get_color"].as_str().map(|text| &text[..2]),
            Some("0x")
        );
        assert!(row["layout"]["caption_ink_ids"][0].is_number());
        let bytes = row["layout"]["on_paint_prologue"].as_str().unwrap();
        assert!(!bytes.starts_with("0x") && bytes.len() % 2 == 0);
        assert!(row["version"][0].is_number());
    }
}
