//! The coloured icon of a file or folder, by its name, the same in every part of
//! the window: today's `FileIcons.tsx` over the two packs it ships.
//!
//! `ui::file_icon(path)` and `ui::folder_icon(path, open)` are elements, used
//! like `ui::icon`. The rules are today's (`icon-registry.ts`,
//! `material-icon-theme.ts`, `vscode-icon-theme.ts`); the lookup tables are
//! `icon-map.tsv` beside each pack's pictures, written from the same npm
//! packages today's app reads. Pictures are drawn in their own colours, at the
//! screen's exact size, and each once.
//!
//! The pictures travel as folders beside the program (`material-icons/`,
//! `vscode-icons/`, `aurora.png`). A pack or picture that is not there leaves
//! the plain symbol and says so once in the log.

mod custom;
#[cfg(test)]
mod custom_tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::*;

use crate::{icon, Name};

const AURORA_FOLDER: &str = ".aurora";
/// The mark of a rule file in `.aurora/`, as today draws it: a picture beside
/// the packs, like Aurora's own folder.
const RULES: &str = "aurora-rules.svg";

/// The chosen pack (`explorerIconPack`): one of the two shipped, or an
/// imported one by its id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconPack {
    #[default]
    Material,
    Vscode,
    Imported(SharedString),
}

impl IconPack {
    pub fn from_id(id: &str) -> Self {
        match id {
            "" | "material" => Self::Material,
            "vscode" => Self::Vscode,
            _ => Self::Imported(id.to_string().into()),
        }
    }

    /// Where the shipped pictures of it are. An imported pack's own are in
    /// memory; what it lacks is Material's, as today.
    fn folder(&self) -> &'static str {
        match self {
            Self::Vscode => "vscode-icons",
            Self::Material | Self::Imported(_) => "material-icons",
        }
    }
}

/// The imported packs' `(id, name)`, by id. Set once they have been read; watch
/// it with `observe_global` to list them.
#[derive(Default)]
pub struct IconPackList(pub Vec<(SharedString, SharedString)>);

impl Global for IconPackList {}

/// `table → key → picture`.
type Tables = HashMap<String, HashMap<String, String>>;

/// What a name is drawn with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Picture {
    /// `<pack>/<name>.svg`.
    Asset(String),
    /// Aurora's own folder.
    Aurora,
    /// A rule file of `.aurora/`.
    Rules,
    /// One of the chosen imported pack's own pictures, by its name in it.
    Imported(String),
}

struct Icons {
    folder: PathBuf,
    pack: IconPack,
    log: fn(&str),
    /// By the folder of a shipped pack.
    tables: HashMap<&'static str, Option<Rc<Tables>>>,
    /// The imported packs, once read.
    imported: Option<HashMap<String, Rc<custom::CustomPack>>>,
    /// By picture and size in the screen's pixels; `None` could not be drawn.
    drawn: HashMap<(IconPack, Picture, u32), Option<Arc<RenderImage>>>,
}

impl Global for Icons {}

fn default_folder() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .filter(|folder| folder.join("material-icons").is_dir())
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
}

fn icons(cx: &mut App) -> &mut Icons {
    if !cx.has_global::<Icons>() {
        cx.set_global(Icons {
            folder: default_folder(),
            pack: IconPack::default(),
            log: |line| eprintln!("{line}"),
            tables: HashMap::new(),
            imported: None,
            drawn: HashMap::new(),
        });
    }
    cx.global_mut::<Icons>()
}

/// Follow the person's saved pack (`explorerIconPack`): call with what the
/// engine holds when the window starts and whenever the setting changes. What
/// is on screen changes at once.
pub fn set_icon_pack(id: &str, cx: &mut App) {
    let pack = IconPack::from_id(id);
    if icons(cx).pack != pack {
        icons(cx).pack = pack;
        say_if_gone(cx);
        cx.refresh_windows();
    }
}

pub fn icon_pack(cx: &mut App) -> IconPack {
    icons(cx).pack.clone()
}

/// Hand over the saved imported packs (the text of `customIconPacks`). They are
/// read off the window's thread; what is on screen changes when they are in.
pub fn set_custom_icon_packs(json: String, cx: &mut App) {
    let read = cx.background_executor().spawn(async move { custom::parse(json) });
    cx.spawn(async move |cx| {
        let (packs, problems) = read.await;
        cx.update(|cx| {
            let log = icons(cx).log;
            for problem in problems {
                log(&problem);
            }
            let mut list: Vec<(SharedString, SharedString)> = packs
                .iter()
                .map(|p| (p.id.clone().into(), p.name.clone().into()))
                .collect();
            list.sort_by_key(|(id, _)| id.to_lowercase());
            let icons = icons(cx);
            icons.imported = Some(packs.into_iter().map(|p| (p.id.clone(), Rc::new(p))).collect());
            icons.drawn.clear();
            say_if_gone(cx);
            cx.set_global(IconPackList(list));
            cx.refresh_windows();
        });
    })
    .detach();
}

/// Whether the imported packs have been handed over and read.
pub fn icon_packs_read(cx: &mut App) -> bool {
    icons(cx).imported.is_some()
}

/// A chosen pack that is not among those read is drawn as Material: say so.
fn say_if_gone(cx: &mut App) {
    let icons = icons(cx);
    if let (IconPack::Imported(id), Some(read)) = (&icons.pack, &icons.imported) {
        if !read.contains_key(id.as_ref()) {
            (icons.log)(&format!("the chosen icon pack {id} is not there: Material is shown"));
        }
    }
}

/// The imported pack now drawn with, if the chosen one is imported and read.
fn imported(cx: &mut App) -> Option<Rc<custom::CustomPack>> {
    let icons = icons(cx);
    let IconPack::Imported(id) = &icons.pack else {
        return None;
    };
    icons.imported.as_ref()?.get(id.as_ref()).cloned()
}

/// Where the pack folders are, if not beside the program.
pub fn set_icon_folder(folder: PathBuf, cx: &mut App) {
    let icons = icons(cx);
    icons.folder = folder;
    icons.tables.clear();
    icons.drawn.clear();
}

/// Where the lines about a missing pack or picture go (the window's log).
pub fn set_icon_log(log: fn(&str), cx: &mut App) {
    icons(cx).log = log;
}

/// A file or folder named by its path or name alone.
#[derive(IntoElement)]
pub struct FileIcon {
    path: SharedString,
    /// `Some(open)` for a folder.
    folder: Option<bool>,
    size: Pixels,
    fallback: Name,
}

pub fn file_icon(path: impl Into<SharedString>) -> FileIcon {
    FileIcon {
        path: path.into(),
        folder: None,
        size: aurora_theme::icon::MD,
        fallback: Name::FileRead,
    }
}

pub fn folder_icon(path: impl Into<SharedString>, open: bool) -> FileIcon {
    FileIcon {
        folder: Some(open),
        fallback: Name::Folder,
        ..file_icon(path)
    }
}

impl FileIcon {
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for FileIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pixels = (f32::from(self.size) * window.scale_factor()).round() as u32;
        let slot = div().flex_none().size(self.size);
        match drawn(&self.path, self.folder, pixels.max(1), cx) {
            Some(image) => slot.child(img(ImageSource::Render(image)).size_full()),
            None => slot.child(icon(self.fallback).size(self.size)),
        }
    }
}

/// The picture for a path, drawn for `pixels` of screen; `None` when its pack
/// or file cannot be read.
pub fn drawn(
    path: &str,
    folder: Option<bool>,
    pixels: u32,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let picture = picture_of(path, folder, cx)?;
    of_picture(picture, folder.is_some(), pixels, cx)
}

fn of_picture(
    picture: Picture,
    folder: bool,
    pixels: u32,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let pack = icons(cx).pack.clone();
    let key = (pack.clone(), picture, pixels);
    if let Some(known) = icons(cx).drawn.get(&key) {
        return known.clone();
    }
    let made = match &key.1 {
        Picture::Imported(name) => imported(cx)
            .ok_or_else(|| "its pack is not there".to_string())
            .and_then(|own| own.draw(name, pixels, cx).map_err(|e| format!("{name} of {}: {e}", own.id))),
        shipped => {
            let root = icons(cx).folder.clone();
            rasterize(&root, &pack, shipped, pixels, cx)
        }
    };
    let made = match made {
        Ok(image) => Some(image),
        Err(error) => {
            (icons(cx).log)(&format!("a file icon was not drawn: {error}"));
            // A broken picture of an imported pack: the plain one, as today.
            matches!(key.1, Picture::Imported(_))
                .then(|| of_picture(plain(folder), folder, pixels, cx))
                .flatten()
        }
    };
    icons(cx).drawn.insert(key, made.clone());
    made
}

/// What today draws when a pack has nothing for a name.
fn plain(folder: bool) -> Picture {
    Picture::Asset(if folder { "folder" } else { "file" }.to_string())
}

fn rasterize(
    root: &Path,
    pack: &IconPack,
    picture: &Picture,
    pixels: u32,
    cx: &App,
) -> Result<Arc<RenderImage>, String> {
    let file = match picture {
        Picture::Asset(name) => root.join(pack.folder()).join(format!("{name}.svg")),
        Picture::Aurora => root.join("aurora.png"),
        Picture::Rules => root.join(RULES),
        Picture::Imported(name) => return Err(format!("{name} is not a file")),
    };
    let said = |error: &dyn std::fmt::Display| format!("{}: {error}", file.display());
    if *picture == Picture::Aurora {
        let mut pixels = image::open(&file)
            .map_err(|e| said(&e))?
            .resize(pixels, pixels, image::imageops::FilterType::Lanczos3)
            .into_rgba8();
        // GPUI reads blue, green, red, alpha.
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        return Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])));
    }
    let bytes = std::fs::read(&file).map_err(|e| said(&e))?;
    let renderer = cx.svg_renderer();
    let svg = renderer.parse_svg(&bytes).map_err(|e| said(&e))?;
    let side = DevicePixels(pixels as i32);
    renderer
        .render_parsed(&svg, SvgSize::Size(size(side, side)))
        .map_err(|e| said(&e))
}

fn read_tables(file: &Path) -> Result<Tables, String> {
    let words = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut tables = Tables::new();
    for line in words.lines() {
        let mut parts = line.split('\t');
        if let (Some(table), Some(key), Some(value)) = (parts.next(), parts.next(), parts.next()) {
            tables
                .entry(table.to_string())
                .or_default()
                .insert(key.to_string(), value.to_string());
        }
    }
    Ok(tables)
}

fn tables(cx: &mut App) -> Option<Rc<Tables>> {
    let pack = icons(cx).pack.folder();
    if let Some(known) = icons(cx).tables.get(pack) {
        return known.clone();
    }
    let file = icons(cx).folder.join(pack).join("icon-map.tsv");
    let read = match read_tables(&file) {
        Ok(tables) => Some(Rc::new(tables)),
        Err(error) => {
            (icons(cx).log)(&format!("the icon pack was not read: {error}"));
            None
        }
    };
    icons(cx).tables.insert(pack, read.clone());
    read
}

/// What a path is drawn with in the pack now chosen.
pub fn picture_of(path: &str, folder: Option<bool>, cx: &mut App) -> Option<Picture> {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let lower = name.to_lowercase();
    if folder.is_some() {
        if lower.trim() == AURORA_FOLDER || lower.trim() == "aurora" {
            return Some(Picture::Aurora);
        }
    } else if lower.ends_with(".md")
        && path
            .replace('\\', "/")
            .contains(&format!("/{AURORA_FOLDER}/"))
    {
        return Some(Picture::Rules);
    }
    if let Some(own) = imported(cx) {
        return Some(match own.choose(name, &lower, folder) {
            Some(icon) => Picture::Imported(icon.to_string()),
            None => plain(folder.is_some()),
        });
    }
    let tables = tables(cx)?;
    Some(Picture::Asset(match icons(cx).pack {
        IconPack::Vscode => vscode(&tables, name, &lower, folder),
        IconPack::Material | IconPack::Imported(_) => material(&tables, name, &lower, folder),
    }))
}

fn find<'a>(tables: &'a Tables, table: &str, key: &str) -> Option<&'a String> {
    tables.get(table)?.get(key)
}

/// `getIconName` of `material-icon-theme.ts`.
fn material(tables: &Tables, name: &str, lower: &str, folder: Option<bool>) -> String {
    if let Some(open) = folder {
        let (by_name, usual, plain) = if open {
            ("folderNamesExpanded", "folderExpanded", "folder-open")
        } else {
            ("folderNames", "folder", "folder")
        };
        return find(tables, by_name, lower)
            .or_else(|| find(tables, "default", usual))
            .map_or_else(|| plain.to_string(), String::clone);
    }
    if let Some(found) =
        find(tables, "fileNames", name).or_else(|| find(tables, "fileNames", lower))
    {
        return found.clone();
    }
    let parts: Vec<&str> = name.split('.').collect();
    if parts.len() > 2 {
        let compound = parts[parts.len() - 2..].join(".").to_lowercase();
        if let Some(found) = find(tables, "fileExtensions", &compound) {
            return found.clone();
        }
    }
    let extension = parts.last().copied().unwrap_or_default().to_lowercase();
    if !extension.is_empty() {
        if let Some(found) = find(tables, "fileExtensions", &extension) {
            return found.clone();
        }
        let language = match extension.as_str() {
            "ts" => "typescript",
            "js" => "javascript",
            "py" => "python",
            "rs" => "rust",
            "go" => "go",
            "rb" => "ruby",
            "java" => "java",
            "c" | "h" => "c",
            "cpp" | "hpp" => "cpp",
            "cs" => "csharp",
            "php" => "php",
            "swift" => "swift",
            "kt" => "kotlin",
            "scala" => "scala",
            "r" => "r",
            "lua" => "lua",
            "pl" => "perl",
            "sh" | "bash" | "zsh" => "shell",
            "ps1" => "powershell",
            "sql" => "database",
            "graphql" | "gql" => "graphql",
            _ => "",
        };
        if let Some(found) = find(tables, "languageIds", language) {
            return found.clone();
        }
    }
    "file".into()
}

/// `vscode-icons-js` as `vscode-icon-theme.ts` asks it.
fn vscode(tables: &Tables, name: &str, lower: &str, folder: Option<bool>) -> String {
    let file = if let Some(open) = folder {
        let closed = find(tables, "folderNames", lower)
            .map_or("default_folder.svg", String::as_str);
        if open {
            format!("{}_opened.svg", closed.split('.').next().unwrap_or(closed))
        } else {
            closed.to_string()
        }
    } else {
        vscode_file(tables, name)
            .unwrap_or("default_file.svg")
            .to_string()
    };
    // `normalizeVscodeIconAssetName`.
    let asset = match file.as_str() {
        "file_type_pdf.svg" => "file-type-pdf2.svg".to_string(),
        "file_type_affectscript.svg" => "default-file.svg".to_string(),
        other => other.replace('_', "-"),
    };
    asset.trim_end_matches(".svg").to_string()
}

fn vscode_file<'a>(tables: &'a Tables, name: &str) -> Option<&'a str> {
    if let Some(found) = find(tables, "fileNames", name) {
        return Some(found);
    }
    let parts: Vec<&str> = name.split('.').collect();
    let last = parts.last().copied().unwrap_or_default();
    if parts.len() > 2 {
        let compound = parts[parts.len() - 2..].join(".");
        if let Some(found) = find(tables, "extensions2", &compound) {
            return Some(found);
        }
    }
    if last.is_empty() {
        return None;
    }
    find(tables, "extensions1", last)
        .or_else(|| find(tables, "languages", last))
        .map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::{drawn, file_icon, folder_icon, icon_pack, picture_of, set_icon_folder, set_icon_log};
    use super::{set_icon_pack, IconPack, Picture};
    use gpui_kit::TestAppContext;
    use std::sync::Arc;
    use std::sync::Mutex;

    /// Printed by today's own code (`resolveMaterialExplorerIcon`,
    /// `resolveVsCodeExplorerIcon`): name, open folder or a file, picture.
    type Case = (&'static str, Option<bool>, &'static str);
    const MATERIAL: &[Case] = &[
        ("package.json", None, "nodejs"),
        (".gitignore", None, "git"),
        ("Cargo.toml", None, "toml"),
        ("App.tsx", None, "react_ts"),
        ("app.test.ts", None, "test-ts"),
        ("main.rs", None, "rust"),
        ("LICENSE", None, "license"),
        ("notes.zzunknown", None, "file"),
        ("README.md", None, "readme"),
        ("vite.config.ts", None, "vite"),
        ("index.d.ts", None, "typescript-def"),
        ("a.PDF", None, "pdf"),
        ("Dockerfile", None, "docker"),
        ("noextension", None, "file"),
        ("trailing.", None, "file"),
        ("script.ps1", None, "powershell"),
        ("x.py", None, "python"),
        ("CMakeLists.txt", None, "cmake"),
        ("src", Some(false), "folder-src"),
        ("src", Some(true), "folder-src-open"),
        (".github", Some(false), "folder-github"),
        (".github", Some(true), "folder-github-open"),
        ("public", Some(false), "folder-public"),
        ("public", Some(true), "folder-public-open"),
        ("node_modules", Some(false), "folder-node"),
        ("node_modules", Some(true), "folder-node-open"),
        ("SRC", Some(false), "folder-src"),
        ("SRC", Some(true), "folder-src-open"),
        ("zz-unknown", Some(false), "folder"),
        ("zz-unknown", Some(true), "folder-open"),
    ];
    const VSCODE: &[Case] = &[
        ("package.json", None, "file-type-npm"),
        (".gitignore", None, "file-type-git"),
        ("Cargo.toml", None, "file-type-light-toml"),
        ("App.tsx", None, "file-type-reactts"),
        ("app.test.ts", None, "file-type-testts"),
        ("main.rs", None, "file-type-light-rust"),
        ("LICENSE", None, "default-file"),
        ("notes.zzunknown", None, "default-file"),
        ("README.md", None, "file-type-markdown"),
        ("vite.config.ts", None, "file-type-vite"),
        ("index.d.ts", None, "file-type-typescriptdef"),
        ("a.PDF", None, "default-file"),
        ("Dockerfile", None, "default-file"),
        ("noextension", None, "default-file"),
        ("trailing.", None, "default-file"),
        ("script.ps1", None, "file-type-powershell"),
        ("x.py", None, "file-type-python"),
        ("CMakeLists.txt", None, "file-type-text"),
        ("src", Some(false), "folder-type-src"),
        ("src", Some(true), "folder-type-src-opened"),
        (".github", Some(false), "folder-type-github"),
        (".github", Some(true), "folder-type-github-opened"),
        ("public", Some(false), "folder-type-public"),
        ("public", Some(true), "folder-type-public-opened"),
        ("node_modules", Some(false), "folder-type-light-node"),
        ("node_modules", Some(true), "folder-type-light-node-opened"),
        ("SRC", Some(false), "folder-type-src"),
        ("SRC", Some(true), "folder-type-src-opened"),
        ("zz-unknown", Some(false), "default-folder"),
        ("zz-unknown", Some(true), "default-folder-opened"),
    ];

    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());

    #[gpui_kit::test]
    fn both_packs_choose_as_today_and_every_choice_draws_in_colour(cx: &mut TestAppContext) {
        cx.update(|cx| {
            assert_eq!(icon_pack(cx), IconPack::Material, "today's default");
            for (id, cases) in [("material", MATERIAL), ("vscode", VSCODE)] {
                set_icon_pack(id, cx);
                for (name, folder, picture) in cases {
                    let path = format!("D:\\demo\\orbit\\{name}");
                    assert_eq!(
                        picture_of(&path, *folder, cx),
                        Some(Picture::Asset(picture.to_string())),
                        "{id} {name} {folder:?}"
                    );
                    let image = drawn(&path, *folder, 16, cx)
                        .unwrap_or_else(|| panic!("{id} {picture} is not drawn"));
                    assert_eq!(image.size(0).width.0, 16, "{id} {picture}");
                    let colored = image.as_bytes(0).unwrap().chunks_exact(4).any(|p| {
                        p[3] > 0 && (p[0].abs_diff(p[1]) > 8 || p[1].abs_diff(p[2]) > 8)
                    });
                    // Some marks are one dark ink (VS Code Icons' Rust is);
                    // these two are coloured in both packs.
                    if ["App.tsx", "src"].contains(name) {
                        assert!(colored, "{id} {picture} lost its colours");
                    }
                }
            }
            // Sharp at 150 and 200 %: drawn at the pixels asked, and once.
            for pixels in [24, 32] {
                let one = drawn("main.rs", None, pixels, cx).unwrap();
                assert_eq!(one.size(0).width.0, pixels as i32);
                assert!(Arc::ptr_eq(&one, &drawn("other/main.rs", None, pixels, cx).unwrap()));
            }
            set_icon_pack("a-pack-that-is-gone", cx);
            assert_eq!(
                picture_of("x/main.rs", None, cx),
                Some(Picture::Asset("rust".into())),
                "Material is shown for a pack that is not there"
            );
            assert_eq!(picture_of("x/.aurora", Some(false), cx), Some(Picture::Aurora));
            assert_eq!(picture_of("x/.aurora/rule.md", None, cx), Some(Picture::Rules));
            assert!(drawn("x/.aurora", Some(false), 16, cx).is_some());
            assert!(drawn("x/.aurora/rule.md", None, 16, cx).is_some());
            // The elements themselves are made without a window.
            let _ = (file_icon("a.rs"), folder_icon("src", true));
        });
    }

    #[gpui_kit::test]
    fn a_missing_pack_says_so_once_and_gives_no_picture(cx: &mut TestAppContext) {
        cx.update(|cx| {
            set_icon_log(|line| SAID.lock().unwrap().push(line.to_string()), cx);
            set_icon_folder("Z:\\no\\such\\folder".into(), cx);
            for name in ["a.rs", "b.ts", "c.md"] {
                assert!(drawn(name, None, 16, cx).is_none());
            }
        });
        let said = SAID.lock().unwrap();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("icon pack was not read"));
    }
}
