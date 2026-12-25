use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Serialize)]
pub struct Envelope<T: Serialize> {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorPayload>,
}

#[derive(Debug, Serialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
}

impl<T: Serialize> Envelope<T> {
    pub fn ok(data: T) -> Self {
        Self {
            ok: true,
            data: Some(data),
            error: None,
        }
    }
}

impl Envelope<()> {
    pub fn err(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(ErrorPayload {
                code: code.into(),
                message: message.into(),
            }),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitResult {
    pub library_dir: String,
    pub seeded: bool,
    pub entry_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntriesResult {
    pub entries: Vec<EntryDto>,
    pub breadcrumbs: Vec<BreadcrumbDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BreadcrumbDto {
    pub id: Option<String>,
    pub title: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryDto {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub cover_url: Option<String>,
    pub is_folder: bool,
    pub kind: String,
    pub markdown: bool,
    pub read_only: bool,
    pub locked: bool,
    pub pinned: bool,
    pub parent_id: Option<String>,
    pub rel: String,
    pub snippet: String,
    pub created: u64,
    pub modified: u64,
    pub tags: Vec<String>,
    pub child_count: usize,
    pub word_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentDto {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub kind: String,
    pub markdown: bool,
    pub read_only: bool,
    pub lossless_editable: bool,
    pub read_only_reason: Option<String>,
    pub locked: bool,
    pub pinned: bool,
    pub parent_id: Option<String>,
    pub rel: String,
    pub modified: u64,
    pub markdown_body: String,
    pub blocks: Vec<BlockDto>,
    pub outline: Vec<OutlineItemDto>,
    pub word_count: usize,
    pub char_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockDto {
    pub index: usize,
    pub kind: String,
    pub level: Option<u8>,
    pub text: String,
    pub done: Option<bool>,
    pub lang: Option<String>,
    pub src: Option<String>,
    pub resolved_path: Option<String>,
    pub depth: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineItemDto {
    pub block_index: usize,
    pub level: u8,
    pub text: String,
    pub line_index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverDto {
    pub src: String,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub resolved_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichMarksDto {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub code: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotation_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotation_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline: Option<RichInlineDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichInlineDto {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_xml: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichRunDto {
    pub text: String,
    #[serde(default)]
    pub marks: RichMarksDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichTableCellDto {
    #[serde(default)]
    pub blocks: Vec<RichBlockDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default = "default_span")]
    pub colspan: u32,
    #[serde(default = "default_span")]
    pub rowspan: u32,
    #[serde(default)]
    pub covered: bool,
}

fn default_span() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichTableDto {
    #[serde(default)]
    pub col_widths: Vec<f32>,
    #[serde(default = "default_header_rows")]
    pub header_rows: usize,
    #[serde(default)]
    pub header_col: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default)]
    pub rows: Vec<Vec<RichTableCellDto>>,
}

fn default_header_rows() -> usize {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichBlockDto {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub runs: Vec<RichRunDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default)]
    pub folded: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<RichBlockDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<RichTableDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board_svg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board_scene_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countdown_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countdown_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countdown_duration: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countdown_start: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_xml: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RichDocumentDto {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub cover: Option<CoverDto>,
    pub kind: String,
    pub markdown: bool,
    pub read_only: bool,
    pub locked: bool,
    pub pinned: bool,
    pub parent_id: Option<String>,
    pub rel: String,
    pub created: u64,
    pub modified: u64,
    pub props: Option<String>,
    pub tags: Vec<String>,
    pub blocks: Vec<RichBlockDto>,
    pub outline: Vec<RichOutlineItemDto>,
    pub backlinks: Vec<BacklinkDto>,
    pub markdown_body: String,
    pub word_count: usize,
    pub char_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RichOutlineItemDto {
    pub block_id: String,
    pub level: u8,
    pub text: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveRichDocumentInput {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub cover: Option<CoverDto>,
    #[serde(default)]
    pub blocks: Vec<RichBlockDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateMetaInput {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub clear_icon: bool,
    #[serde(default)]
    pub cover_src: Option<String>,
    #[serde(default)]
    pub cover_x: Option<f32>,
    #[serde(default)]
    pub cover_y: Option<f32>,
    #[serde(default)]
    pub clear_cover: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardDto {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub pinned: bool,
    pub locked: bool,
    pub parent_id: Option<String>,
    pub rel: String,
    pub modified: u64,
    pub scene_json: String,
    pub svg: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseDto {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub pinned: bool,
    pub locked: bool,
    pub parent_id: Option<String>,
    pub rel: String,
    pub modified: u64,
    pub tables: Vec<DbTableDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbTableDto {
    pub id: String,
    pub name: String,
    pub fields: Vec<DbFieldDto>,
    pub views: Vec<DbViewDto>,
    pub records: Vec<DbRecordDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbFieldDto {
    pub id: String,
    pub name: String,
    pub ty: String,
    pub computed: bool,
    pub options: Vec<DbSelectOptionDto>,
    pub precision: Option<u8>,
    pub currency: String,
    pub max_stars: u8,
    pub prefix: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbSelectOptionDto {
    pub id: String,
    pub name: String,
    pub color: u8,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbViewDto {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub stack_field_id: Option<String>,
    pub hidden_field_ids: Vec<String>,
    pub field_order: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbRecordDto {
    pub id: String,
    pub auto: u64,
    pub created: i64,
    pub modified: i64,
    pub cells: HashMap<String, DbCellDto>,
    pub body: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbCellDto {
    pub kind: String,
    pub display: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bool_val: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum DbMutationInput {
    AddRecord {
        #[serde(rename = "tableId")]
        table_id: String,
        #[serde(default)]
        cells: HashMap<String, serde_json::Value>,
    },
    UpdateCell {
        #[serde(rename = "tableId")]
        table_id: String,
        #[serde(rename = "recordId")]
        record_id: String,
        #[serde(rename = "fieldId")]
        field_id: String,
        value: serde_json::Value,
    },
    DeleteRecord {
        #[serde(rename = "tableId")]
        table_id: String,
        #[serde(rename = "recordId")]
        record_id: String,
    },
    MoveKanbanCard {
        #[serde(rename = "tableId")]
        table_id: String,
        #[serde(rename = "stackFieldId")]
        stack_field_id: String,
        #[serde(rename = "recordId")]
        record_id: String,
        #[serde(rename = "targetOptionId")]
        target_option_id: Option<String>,
    },
    AddField {
        #[serde(rename = "tableId")]
        table_id: String,
        name: String,
        #[serde(rename = "fieldType")]
        field_type: String,
        #[serde(default)]
        options: Vec<String>,
    },
    AddSelectOption {
        #[serde(rename = "tableId")]
        table_id: String,
        #[serde(rename = "fieldId")]
        field_id: String,
        name: String,
        #[serde(default)]
        color: u8,
    },
    AddView {
        #[serde(rename = "tableId")]
        table_id: String,
        kind: String,
        name: String,
    },
    RenameTable {
        #[serde(rename = "tableId")]
        table_id: String,
        name: String,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionDto {
    pub name: String,
    pub ms: u64,
    pub size: u64,
    pub label: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLineDto {
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BacklinkDto {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub kind: String,
    pub snippet: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MermaidResultDto {
    pub svg: String,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedAssetDto {
    pub rel_path: String,
    pub url: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashEntryDto {
    pub id: String,
    pub title: String,
    pub is_folder: bool,
    pub kind: String,
    pub deleted: u64,
    pub parent_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHitDto {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub is_folder: bool,
    pub kind: String,
    pub rel: String,
    pub snippet: String,
    pub match_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocStatsDto {
    pub id: String,
    pub word_count: usize,
    pub char_count: usize,
    pub block_count: usize,
    pub created: u64,
    pub modified: u64,
    pub format: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashOpResult {
    pub id: String,
    pub trashed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOpResult {
    pub id: String,
    pub restored: bool,
    pub moved_to_root: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgeOpResult {
    pub id: String,
    pub purged: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmptyTrashResult {
    pub purged_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportGuidesResult {
    pub folder_id: String,
    pub folder_name: String,
    pub entry_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInfoDto {
    pub library_dir: String,
    pub note_count: usize,
    pub board_count: usize,
    pub database_count: usize,
    pub folder_count: usize,
    pub trash_count: usize,
    pub total_bytes: u64,
}
