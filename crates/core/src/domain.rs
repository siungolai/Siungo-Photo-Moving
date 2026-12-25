//! 领域模型：本项目的语言（见 CONTEXT.md）在代码里的落点。
//!
//! 逐模块对齐 Python `domain.py`。这里只有数据结构与纯规则，不含任何 I/O 或界面依赖。

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- 常量

/// 被当作视频的扩展名。
pub const VIDEO_EXTENSIONS: &[&str] = &[
    ".mp4", ".mov", ".mts", ".m2ts", ".avi", ".mkv", ".insv", ".mxf",
];

/// 常规图片。
pub const IMAGE_EXTENSIONS: &[&str] = &[
    ".jpg", ".jpeg", ".png", ".tif", ".tiff", ".bmp", ".gif", ".webp", ".heic", ".heif",
];

/// 各家相机的 RAW。
pub const RAW_EXTENSIONS: &[&str] = &[
    ".arw", ".srf", ".sr2", ".cr2", ".cr3", ".crw", ".nef", ".nrw", ".dng", ".raf", ".orf",
    ".rw2", ".raw", ".srw", ".pef", ".3fr", ".iiq", ".rwl",
];

/// 侧车文件：本身不是素材，但跟随同主群的素材一起搬。
pub const SIDECAR_EXTENSIONS: &[&str] = &[".xmp", ".aae", ".dop", ".pp3", ".thm", ".lrv"];

pub const CSV_EXTENSION: &str = ".csv";

/// 会被整理的对象 = 图片 + RAW + 视频（Python `MEDIA_EXTENSIONS`）。
pub fn is_media_extension(ext: &str) -> bool {
    IMAGE_EXTENSIONS.contains(&ext) || RAW_EXTENSIONS.contains(&ext) || VIDEO_EXTENSIONS.contains(&ext)
}

/// 侧车扩展名判定。
pub fn is_sidecar_extension(ext: &str) -> bool {
    SIDECAR_EXTENSIONS.contains(&ext)
}

/// 按 Python `PurePath.suffix` 的口径取小写扩展名（含点；没有则空串）。
///
/// 与 `Path::extension()` 的差别：末尾是点（`"foo."`）或以点开头的隐藏名（`".xmp"`）在
/// Python 里没有后缀，这里照同样的规则，避免与参考实现漂移。
pub fn file_suffix_lower(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match last.rfind('.') {
        Some(index) if index > 0 && index < last.len() - 1 => last[index..].to_lowercase(),
        _ => String::new(),
    }
}

/// 按 Python `PurePath.stem` 的口径取文件主干（未归一化）。
fn py_file_stem(name: &str) -> &str {
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match last.rfind('.') {
        Some(index) if index > 0 && index < last.len() - 1 => &last[..index],
        _ => last,
    }
}

/// 把任意文件名归一成「文件主干」：去掉最后一个扩展名、去空白、转大写。
///
/// 匹配键在本项目中忽略扩展名与大小写（见 ADR-0001）。
pub fn normalise_stem(name: &str) -> String {
    let text = name.trim();
    if text.is_empty() {
        return String::new();
    }
    py_file_stem(text).trim().to_uppercase()
}

/// 文件名是不是视频（按扩展名小写判定）。
pub fn is_video_name(name: &str) -> bool {
    VIDEO_EXTENSIONS.contains(&file_suffix_lower(name).as_str())
}

/// 取路径最后一段（Python `Path.name`；末尾没有名字时为空串）。
pub fn path_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

// ---------------------------------------------------------------- 枚举

/// 三分类 + 视频。值是文件夹默认名，也是界面展示名。
///
/// 声明顺序即 `CATEGORY_ORDER`：精修 → 保留 → 不保留 → 视频。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Category {
    #[serde(rename = "精修")]
    Retouch,
    #[serde(rename = "保留")]
    Keep,
    #[serde(rename = "不保留")]
    Reject,
    #[serde(rename = "视频")]
    Video,
}

impl Category {
    /// `CATEGORY_ORDER` 的逐字落点：改顺序只改这里。
    pub const ORDER: [Category; 4] = [
        Category::Retouch,
        Category::Keep,
        Category::Reject,
        Category::Video,
    ];

    /// 枚举值的展示名 / 默认文件夹名。
    pub fn value(self) -> &'static str {
        match self {
            Category::Retouch => "精修",
            Category::Keep => "保留",
            Category::Reject => "不保留",
            Category::Video => "视频",
        }
    }

    /// 从展示名（config.json 的键）反查分类。
    pub fn from_value(value: &str) -> Option<Category> {
        Category::ORDER.into_iter().find(|item| item.value() == value)
    }

    /// 视频不参与三分类。
    pub fn is_classification(self) -> bool {
        self != Category::Video
    }

    /// 在计划、报告与界面里的先后（`CATEGORY_ORDER` 的下标）。
    pub fn order(self) -> usize {
        Category::ORDER
            .iter()
            .position(|item| *item == self)
            .unwrap_or(Category::ORDER.len())
    }
}

/// 不搬运但需要让人知道的结果 / 缘由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Outcome {
    #[serde(rename = "已移动")]
    Moved,
    #[serde(rename = "已在目标位置")]
    AlreadyPlaced,
    #[serde(rename = "目标同名，跳过")]
    Conflict,
    #[serde(rename = "留在原地")]
    LeftInPlace,
    #[serde(rename = "歧义，需人工确认")]
    Ambiguous,
    #[serde(rename = "清单有行、未见素材")]
    Unmatched,
    #[serde(rename = "拍摄时间无法识别")]
    TimeUnreadable,
    #[serde(rename = "提示")]
    Noted,
    #[serde(rename = "失败")]
    Failed,
}

impl Outcome {
    /// 声明顺序的全部取值（对应 Python 枚举迭代顺序）。
    pub const ALL: [Outcome; 9] = [
        Outcome::Moved,
        Outcome::AlreadyPlaced,
        Outcome::Conflict,
        Outcome::LeftInPlace,
        Outcome::Ambiguous,
        Outcome::Unmatched,
        Outcome::TimeUnreadable,
        Outcome::Noted,
        Outcome::Failed,
    ];

    /// 「需要留意」的类别先后：需要人动手的排前面。
    ///
    /// planner 排问题、reporter 排分组都用这一份，不按中文显示串排。
    pub const ORDER: [Outcome; 8] = [
        Outcome::Conflict,
        Outcome::Ambiguous,
        Outcome::Unmatched,
        Outcome::TimeUnreadable,
        Outcome::Failed,
        Outcome::Noted,
        Outcome::LeftInPlace,
        Outcome::AlreadyPlaced,
    ];

    pub fn value(self) -> &'static str {
        match self {
            Outcome::Moved => "已移动",
            Outcome::AlreadyPlaced => "已在目标位置",
            Outcome::Conflict => "目标同名，跳过",
            Outcome::LeftInPlace => "留在原地",
            Outcome::Ambiguous => "歧义，需人工确认",
            Outcome::Unmatched => "清单有行、未见素材",
            Outcome::TimeUnreadable => "拍摄时间无法识别",
            Outcome::Noted => "提示",
            Outcome::Failed => "失败",
        }
    }

    /// 「需要留意」里先看哪一类；认不出来的取值排在最后。
    pub fn order(self) -> usize {
        Outcome::ORDER
            .iter()
            .position(|item| *item == self)
            .unwrap_or(Outcome::ORDER.len())
    }
}

// ---------------------------------------------------------------- 输入侧

/// 选片清单里的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRow {
    pub line_no: usize,
    pub raw_name: String,
    pub stem: String,
    pub status_raw: String,
    /// `None` 表示状态取值未被识别。
    pub category: Option<Category>,
    pub shot_time: String,
    pub remark: String,
}

/// 一份解析完成的选片清单。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedList {
    pub path: PathBuf,
    pub encoding: String,
    pub delimiter: String,
    /// 语义名 -> 原始列名。
    pub column_map: BTreeMap<String, String>,
    pub rows: Vec<ListRow>,
}

impl ParsedList {
    pub fn unique_stems(&self) -> usize {
        self.rows
            .iter()
            .map(|row| row.stem.as_str())
            .collect::<BTreeSet<_>>()
            .len()
    }
}

/// 扫描范围内发现的一个素材文件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetFile {
    pub path: PathBuf,
    pub stem: String,
    pub ext: String,
    pub is_video: bool,
    pub mtime: f64,
    pub size: u64,
}

impl AssetFile {
    /// 文件名（Python `AssetFile.name`）。
    pub fn name(&self) -> String {
        path_name(&self.path)
    }
}

/// 同主群：磁盘上共享同一文件主干的全部文件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StemGroup {
    pub stem: String,
    pub files: Vec<AssetFile>,
}

impl StemGroup {
    pub fn new(stem: impl Into<String>) -> Self {
        StemGroup {
            stem: stem.into(),
            files: Vec::new(),
        }
    }

    /// 素材文件（图片 + RAW + 视频，不含侧车）。
    pub fn media_files(&self) -> Vec<&AssetFile> {
        self.files
            .iter()
            .filter(|file| is_media_extension(&file.ext))
            .collect()
    }

    /// 整群都是视频才算视频；混合群按素材处理，避免视频被卷进三分类目录。
    pub fn is_video(&self) -> bool {
        let media = self.media_files();
        !media.is_empty() && media.iter().all(|file| file.is_video)
    }

    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// 群内最早的文件修改时间（空群为 0.0）。
    pub fn mtime(&self) -> f64 {
        let mut values = self.files.iter().map(|file| file.mtime);
        match values.next() {
            None => 0.0,
            Some(first) => values.fold(first, f64::min),
        }
    }

    /// 群所在文件夹（取第一个文件的父目录；空群为 `None`）。
    pub fn folder(&self) -> Option<PathBuf> {
        self.files
            .first()
            .and_then(|file| file.path.parent().map(Path::to_path_buf))
    }
}

// ---------------------------------------------------------------- 计划侧

/// 一条待执行的搬运。`size` 由扫描时量好带进来，体积是纯计算。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveAction {
    pub stem: String,
    pub category: Category,
    pub source: PathBuf,
    pub target: PathBuf,
    pub size: u64,
}

/// 一条不搬运但需要让人知道的事。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub stem: String,
    pub outcome: Outcome,
    pub path: Option<PathBuf>,
    pub detail: String,
    pub line_no: Option<usize>,
}

/// 预览：确认过这份计划才会真的搬东西。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovePlan {
    pub work_root: PathBuf,
    pub list_path: PathBuf,
    pub actions: Vec<MoveAction>,
    pub issues: Vec<Issue>,
}

impl MovePlan {
    pub fn new(work_root: PathBuf, list_path: PathBuf) -> Self {
        MovePlan {
            work_root,
            list_path,
            actions: Vec::new(),
            issues: Vec::new(),
        }
    }

    pub fn total_files(&self) -> usize {
        self.actions.len()
    }

    /// 预计搬运体积（纯计算：大小在扫描时就量好了）。
    pub fn total_bytes(&self) -> u64 {
        self.actions.iter().map(|action| action.size).sum()
    }

    /// 既进了计划、又被提示过的主干（覆盖性不变量据此断言）。
    pub fn covered_stems(&self) -> BTreeSet<String> {
        self.actions
            .iter()
            .map(|action| action.stem.clone())
            .chain(self.issues.iter().map(|issue| issue.stem.clone()))
            .collect()
    }

    /// 分类 -> (群数, 文件数)，按 `Category::order` 排序；只列出现过的分类。
    pub fn counts_by_category(&self) -> Vec<(Category, (usize, usize))> {
        let mut stems: BTreeMap<Category, BTreeSet<&str>> = BTreeMap::new();
        let mut files: BTreeMap<Category, usize> = BTreeMap::new();
        for action in &self.actions {
            stems
                .entry(action.category)
                .or_default()
                .insert(action.stem.as_str());
            *files.entry(action.category).or_insert(0) += 1;
        }
        let mut counted: Vec<(Category, (usize, usize))> = stems
            .into_iter()
            .map(|(category, group)| {
                let file_count = files.get(&category).copied().unwrap_or(0);
                (category, (group.len(), file_count))
            })
            .collect();
        counted.sort_by_key(|(category, _)| category.order());
        counted
    }

    /// 按结果分组；分组顺序取首次出现的顺序（消费者再按 `Outcome::order` 排）。
    pub fn issues_by_outcome(&self) -> Vec<(Outcome, Vec<&Issue>)> {
        let mut buckets: Vec<(Outcome, Vec<&Issue>)> = Vec::new();
        for issue in &self.issues {
            match buckets.iter_mut().find(|(outcome, _)| *outcome == issue.outcome) {
                Some((_, group)) => group.push(issue),
                None => buckets.push((issue.outcome, vec![issue])),
            }
        }
        buckets
    }
}

// ---------------------------------------------------------------- 执行侧

/// 单个文件的搬运记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveRecord {
    pub stem: String,
    pub category: Category,
    pub source: PathBuf,
    pub target: PathBuf,
    pub outcome: Outcome,
    pub detail: String,
}

/// 一次执行的汇总。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub moved: Vec<MoveRecord>,
    pub failed: Vec<MoveRecord>,
    pub skipped: Vec<MoveRecord>,
    pub cancelled: bool,
    pub started_at: String,
    pub finished_at: String,
}

impl ExecutionResult {
    pub fn moved_count(&self) -> usize {
        self.moved.len()
    }

    pub fn failed_count(&self) -> usize {
        self.failed.len()
    }

    /// 全部记录：先移动、再跳过、后失败。
    pub fn all_records(&self) -> Vec<&MoveRecord> {
        self.moved
            .iter()
            .chain(self.skipped.iter())
            .chain(self.failed.iter())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 对应 tests/test_domain.py::test_normalise_stem
    #[test]
    fn test_normalise_stem() {
        let cases: [(&str, &str); 7] = [
            ("IMG_0001.JPG", "IMG_0001"),
            ("img_0001.arw", "IMG_0001"),
            ("  IMG_0001.JPG  ", "IMG_0001"),
            ("a.b.jpg", "A.B"),
            ("DSC_0001", "DSC_0001"),
            ("", ""),
            ("   ", ""),
        ];
        for (raw, expected) in cases {
            assert_eq!(normalise_stem(raw), expected);
        }
    }

    /// 对应 tests/test_domain.py::test_is_video_name
    #[test]
    fn test_is_video_name() {
        let cases: [(&str, bool); 5] = [
            ("20260921_C0108.MP4", true),
            ("a.mov", true),
            ("a.JPG", false),
            ("a.arw", false),
            ("", false),
        ];
        for (raw, expected) in cases {
            assert_eq!(is_video_name(raw), expected);
        }
    }

    /// 对应 tests/test_domain.py::test_media_extensions_cover_jpg_arw_mp4
    #[test]
    fn test_media_extensions_cover_jpg_arw_mp4() {
        assert!(is_media_extension(".jpg"));
        assert!(is_media_extension(".arw"));
        assert!(is_media_extension(".mp4"));
    }

    /// 对应 tests/test_domain.py::test_category_classification_flag
    #[test]
    fn test_category_classification_flag() {
        assert!(Category::Retouch.is_classification());
        assert!(Category::Reject.is_classification());
        assert!(!Category::Video.is_classification());
    }

    /// 对应 tests/test_domain.py::test_category_order_comes_from_one_place
    #[test]
    fn test_category_order_comes_from_one_place() {
        let orders: Vec<usize> = Category::ORDER.iter().map(|category| category.order()).collect();
        assert_eq!(orders, vec![0, 1, 2, 3]);
        assert!(Category::Retouch.order() < Category::Keep.order());
        assert!(Category::Keep.order() < Category::Reject.order());
        assert_eq!(Category::Video.order(), 3);
    }

    /// 对应 tests/test_domain.py::test_outcome_order_puts_actionable_ones_first
    #[test]
    fn test_outcome_order_puts_actionable_ones_first() {
        assert!(Outcome::Conflict.order() < Outcome::Ambiguous.order());
        assert!(Outcome::Ambiguous.order() < Outcome::Unmatched.order());
        assert!(Outcome::Unmatched.order() < Outcome::Noted.order());
        assert!(Outcome::Noted.order() < Outcome::AlreadyPlaced.order());
    }

    fn asset(path: &str, ext: &str, is_video: bool, size: u64) -> AssetFile {
        AssetFile {
            path: PathBuf::from(path),
            stem: normalise_stem(path),
            ext: ext.to_string(),
            is_video,
            mtime: 0.0,
            size,
        }
    }

    /// 对应 tests/test_domain.py::test_stem_group_is_video_only_when_all_media_are_video
    #[test]
    fn test_stem_group_is_video_only_when_all_media_are_video() {
        let mut group_a = StemGroup::new("A");
        group_a.files.push(asset("a.mp4", ".mp4", true, 1));
        assert!(group_a.is_video());

        let mut group_b = StemGroup::new("B");
        group_b.files.push(asset("b.jpg", ".jpg", false, 1));
        group_b.files.push(asset("b.mp4", ".mp4", true, 1));
        assert!(!group_b.is_video());
    }

    /// 对应 tests/test_domain.py::test_stem_group_totals
    #[test]
    fn test_stem_group_totals() {
        let mut group = StemGroup::new("C");
        group.files.push(asset("c.jpg", ".jpg", false, 5));
        group.files.push(asset("c.arw", ".arw", false, 10));
        assert_eq!(group.files.len(), 2);
        assert_eq!(group.total_size(), 15);
    }
}