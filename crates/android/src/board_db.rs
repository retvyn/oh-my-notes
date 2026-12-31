use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;

use base64::Engine;
use fdl_core::diagram;
use fdl_core::diff;
use fdl_core::store::{self, DocKind, Entry, Store};
use fdl_core::table::field;
use fdl_core::table::model::{Base, FieldType, SelectOption, Value, ViewKind};
use fdl_core::table::ops::Doc;
use fdl_core::table::sample;
use fdl_core::table::sqlite;
use fdl_core::whiteboard::{self, Board};
use sha2::{Digest, Sha256};
use unicode_width::UnicodeWidthChar;

use crate::bridge::{BridgeError, BridgeResult, is_crypto_locked};
use crate::rich::encode_url_path;
use crate::schema::{
    BoardDto, DatabaseDto, DbCellDto, DbFieldDto, DbMutationInput, DbRecordDto, DbSelectOptionDto,
    DbTableDto, DbViewDto, DiffLineDto, MermaidResultDto, SavedAssetDto, VersionDto,
};

fn parse_u64_id(s: &str, label: &str) -> BridgeResult<u64> {
    s.trim()
        .parse::<u64>()
        .map_err(|_| BridgeError::new("invalid_arg", format!("Invalid {label}: {s}")))
}

fn view_kind_key(k: ViewKind) -> &'static str {
    match k {
        ViewKind::Grid => "grid",
        ViewKind::Kanban => "kanban",
        ViewKind::Calendar => "calendar",
        ViewKind::Gantt => "gantt",
        ViewKind::Form => "form",
    }
}

fn parse_view_kind(s: &str) -> ViewKind {
    match s.trim().to_ascii_lowercase().as_str() {
        "kanban" => ViewKind::Kanban,
        "calendar" => ViewKind::Calendar,
        "gantt" => ViewKind::Gantt,
        "form" => ViewKind::Form,
        _ => ViewKind::Grid,
    }
}

fn cell_to_dto(base: &Base, f: &fdl_core::table::model::Field, v: &Value) -> DbCellDto {
    let display = field::display_in(base, f, v);
    match v {
        Value::Empty => DbCellDto {
            kind: "empty".to_string(),
            display,
            text: None,
            number: None,
            bool_val: None,
            date_ms: None,
            select_ids: None,
            link_ids: None,
        },
        Value::Text(s) => DbCellDto {
            kind: "text".to_string(),
            display,
            text: Some(s.clone()),
            number: None,
            bool_val: None,
            date_ms: None,
            select_ids: None,
            link_ids: None,
        },
        Value::Number(n) => DbCellDto {
            kind: "number".to_string(),
            display,
            text: None,
            number: Some(*n),
            bool_val: None,
            date_ms: None,
            select_ids: None,
            link_ids: None,
        },
        Value::Bool(b) => DbCellDto {
            kind: "bool".to_string(),
            display,
            text: None,
            number: None,
            bool_val: Some(*b),
            date_ms: None,
            select_ids: None,
            link_ids: None,
        },
        Value::Date(ms) => DbCellDto {
            kind: "date".to_string(),
            display,
            text: None,
            number: None,
            bool_val: None,
            date_ms: Some(*ms),
            select_ids: None,
            link_ids: None,
        },
        Value::Select(ids) => DbCellDto {
            kind: "select".to_string(),
            display,
            text: None,
            number: None,
            bool_val: None,
            date_ms: None,
            select_ids: Some(ids.iter().map(u64::to_string).collect()),
            link_ids: None,
        },
        Value::Links(ids) => DbCellDto {
            kind: "links".to_string(),
            display,
            text: None,
            number: None,
            bool_val: None,
            date_ms: None,
            select_ids: None,
            link_ids: Some(ids.iter().map(u64::to_string).collect()),
        },
        Value::Files(_) | Value::List(_) | Value::Error(_) => DbCellDto {
            kind: "text".to_string(),
            display: display.clone(),
            text: Some(display),
            number: None,
            bool_val: None,
            date_ms: None,
            select_ids: None,
            link_ids: None,
        },
    }
}

fn json_to_cell_value(f: &fdl_core::table::model::Field, raw: &serde_json::Value) -> Value {
    if raw.is_null() {
        return Value::Empty;
    }
    match raw {
        serde_json::Value::Bool(b) => match f.ty {
            FieldType::Checkbox => Value::Bool(*b),
            _ => field::parse(f, if *b { "true" } else { "false" }),
        },
        serde_json::Value::Number(n) => match f.ty {
            FieldType::Checkbox => Value::Bool(n.as_f64().unwrap_or(0.) != 0.),
            FieldType::Date => n.as_i64().map_or(Value::Empty, Value::Date),
            FieldType::Number | FieldType::Currency | FieldType::Progress | FieldType::Rating => {
                n.as_f64().map_or(Value::Empty, Value::Number)
            }
            _ => field::parse(f, &n.to_string()),
        },
        serde_json::Value::Array(arr) if f.ty.select() => {
            let mut ids = Vec::new();
            for item in arr {
                if let Some(id_str) = item.as_str() {
                    if let Ok(id) = id_str.parse::<u64>() {
                        ids.push(id);
                    } else if let Some(opt) = f.option_named(id_str) {
                        ids.push(opt.id);
                    }
                } else if let Some(id) = item.as_u64() {
                    ids.push(id);
                }
            }
            Value::Select(ids)
        }
        serde_json::Value::String(s) => {
            if f.ty.select()
                && let Ok(id) = s.trim().parse::<u64>()
                && f.option(id).is_some()
            {
                return Value::Select(vec![id]);
            }
            field::parse(f, s)
        }
        _ => Value::Empty,
    }
}

pub fn build_database_dto(store: &Store, entry: &Entry, base: &Base) -> DatabaseDto {
    let tables = base
        .tables
        .iter()
        .map(|t| {
            let fields = t
                .fields
                .iter()
                .map(|f| DbFieldDto {
                    id: f.id.to_string(),
                    name: f.name.clone(),
                    ty: f.ty.key().to_string(),
                    computed: f.ty.computed(),
                    options: f
                        .opts
                        .options
                        .iter()
                        .map(|o| DbSelectOptionDto {
                            id: o.id.to_string(),
                            name: o.name.clone(),
                            color: o.color,
                        })
                        .collect(),
                    precision: f.opts.precision,
                    currency: f.opts.currency.clone(),
                    max_stars: f.stars(),
                    prefix: f.opts.prefix.clone(),
                })
                .collect();

            let views = t
                .views
                .iter()
                .map(|v| DbViewDto {
                    id: v.id.to_string(),
                    name: v.name.clone(),
                    kind: view_kind_key(v.kind).to_string(),
                    stack_field_id: v.opts.stack.map(|id| id.to_string()),
                    hidden_field_ids: v.opts.hidden.iter().map(u64::to_string).collect(),
                    field_order: v.opts.order.iter().map(u64::to_string).collect(),
                })
                .collect();

            let records = t
                .records
                .iter()
                .map(|r| {
                    let mut cells = HashMap::with_capacity(t.fields.len());
                    for f in &t.fields {
                        let val = r.get(f.id);
                        cells.insert(f.id.to_string(), cell_to_dto(base, f, val));
                    }
                    DbRecordDto {
                        id: r.id.to_string(),
                        auto: r.auto,
                        created: r.created,
                        modified: r.modified,
                        cells,
                        body: r.body.clone(),
                    }
                })
                .collect();

            DbTableDto {
                id: t.id.to_string(),
                name: t.name.clone(),
                fields,
                views,
                records,
            }
        })
        .collect();

    DatabaseDto {
        id: entry.id.clone(),
        title: entry.title.clone(),
        icon: entry.icon.clone(),
        pinned: entry.meta.pinned,
        locked: store.is_locked(&entry.id),
        parent_id: entry.meta.parent.clone(),
        rel: entry.meta.rel.clone(),
        modified: entry.meta.modified,
        tables,
    }
}

pub fn load_board(store: &Store, entry: &Entry) -> BridgeResult<BoardDto> {
    if entry.meta.kind != DocKind::Board {
        return Err(BridgeError::new(
            "invalid_arg",
            format!("Entry {} is not a whiteboard", entry.id),
        ));
    }
    if is_crypto_locked(store, &entry.id) {
        return Err(BridgeError::new("locked", "Encrypted board is locked"));
    }
    let doc = store
        .load(&entry.id)
        .map_err(BridgeError::from_anyhow)?;
    let board = whiteboard::board_of(&doc).cloned().unwrap_or_default();
    let scene_json = board.scene_json();
    Ok(BoardDto {
        id: entry.id.clone(),
        title: entry.title.clone(),
        icon: entry.icon.clone(),
        pinned: entry.meta.pinned,
        locked: store.is_locked(&entry.id),
        parent_id: entry.meta.parent.clone(),
        rel: entry.meta.rel.clone(),
        modified: entry.meta.modified,
        scene_json,
        svg: String::new(),
    })
}

pub fn save_board(
    store: &mut Store,
    id: &str,
    title: &str,
    scene_json: &str,
) -> BridgeResult<BoardDto> {
    if !store.has(id) {
        return Err(BridgeError::new("not_found", format!("Board {id} not found")));
    }
    if store.kind(id) != DocKind::Board {
        return Err(BridgeError::new(
            "invalid_arg",
            format!("Entry {id} is not a whiteboard"),
        ));
    }
    if store.is_locked(id) {
        return Err(BridgeError::new("locked", "Board is locked"));
    }
    if is_crypto_locked(store, id) {
        return Err(BridgeError::new("locked", "Encrypted board is locked"));
    }
    let board = Board::from_scene(scene_json, whiteboard::DEFAULT_HEIGHT)
        .or_else(|| Board::from_file(scene_json).ok())
        .ok_or_else(|| BridgeError::new("parse_error", "Invalid board scene JSON"))?;
    let clean_title = if title.trim().is_empty() {
        "Untitled Board"
    } else {
        title.trim()
    };
    let normalized_scene = board.scene_json();
    let doc = whiteboard::file_doc(board, clean_title);
    store
        .save_editor(id, &doc)
        .map_err(BridgeError::from_anyhow)?;
    let all = store.list();
    let entry = all
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| BridgeError::new("not_found", format!("Board {id} not found")))?;
    Ok(BoardDto {
        id: entry.id.clone(),
        title: entry.title.clone(),
        icon: entry.icon.clone(),
        pinned: entry.meta.pinned,
        locked: store.is_locked(&entry.id),
        parent_id: entry.meta.parent.clone(),
        rel: entry.meta.rel.clone(),
        modified: entry.meta.modified,
        scene_json: normalized_scene,
        svg: String::new(),
    })
}

pub fn create_board(
    store: &mut Store,
    title: &str,
    parent_id: Option<&str>,
    initial_scene_json: Option<&str>,
) -> BridgeResult<BoardDto> {
    let clean_title = match title.trim() {
        "" => "Untitled Board",
        t => t,
    };
    let parent = parent_id.map(str::trim).filter(|s| !s.is_empty());
    let board = initial_scene_json
        .and_then(|s| Board::from_scene(s, whiteboard::DEFAULT_HEIGHT))
        .unwrap_or_default();
    let id = store
        .create_board_in(clean_title, &board, parent)
        .map_err(BridgeError::from_anyhow)?;
    let all = store.list();
    let entry = all
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| BridgeError::new("not_found", format!("Board {id} not found")))?;
    load_board(store, entry)
}

pub fn create_database(
    store: &mut Store,
    title: &str,
    parent_id: Option<&str>,
    template: Option<&str>,
) -> BridgeResult<DatabaseDto> {
    let clean_title = match title.trim() {
        "" => "Untitled Database",
        t => t,
    };
    let parent = parent_id.map(str::trim).filter(|s| !s.is_empty());
    let now = field::now();
    let base = match template.unwrap_or("blank") {
        "demo" | "project" => sample::demo(now),
        _ => Base::blank_named(now, clean_title, "Column"),
    };
    let id = store
        .create_table_in(clean_title, &base, parent)
        .map_err(BridgeError::from_anyhow)?;
    load_database(store, &id)
}

pub fn load_database(store: &mut Store, id: &str) -> BridgeResult<DatabaseDto> {
    if !store.has(id) {
        return Err(BridgeError::new(
            "not_found",
            format!("Database {id} not found"),
        ));
    }
    if is_crypto_locked(store, id) {
        return Err(BridgeError::new("locked", "Encrypted database is locked"));
    }
    let all = store.list();
    let entry = all
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| BridgeError::new("not_found", format!("Database {id} not found")))?;
    if entry.meta.kind != DocKind::Table {
        return Err(BridgeError::new(
            "invalid_arg",
            format!("Entry {id} is not a database"),
        ));
    }
    let path = store
        .file_path(id)
        .ok_or_else(|| BridgeError::new("not_found", format!("Database file missing for {id}")))?;
    let loaded = sqlite::load(&path).map_err(BridgeError::from_anyhow)?;
    let doc = Doc::new(loaded);
    Ok(build_database_dto(store, entry, &doc.base))
}

pub fn mutate_database(
    store: &mut Store,
    id: &str,
    mutation: DbMutationInput,
) -> BridgeResult<DatabaseDto> {
    if !store.has(id) {
        return Err(BridgeError::new(
            "not_found",
            format!("Database {id} not found"),
        ));
    }
    if store.is_locked(id) {
        return Err(BridgeError::new("locked", "Database is locked"));
    }
    if is_crypto_locked(store, id) {
        return Err(BridgeError::new("locked", "Encrypted database is locked"));
    }
    if store.kind(id) != DocKind::Table {
        return Err(BridgeError::new(
            "invalid_arg",
            format!("Entry {id} is not a database"),
        ));
    }
    let path = store
        .file_path(id)
        .ok_or_else(|| BridgeError::new("not_found", format!("Database file missing for {id}")))?;
    let loaded = sqlite::load(&path).map_err(BridgeError::from_anyhow)?;
    let mut doc = Doc::new(loaded);

    match mutation {
        DbMutationInput::AddRecord { table_id, cells } => {
            let tid = parse_u64_id(&table_id, "tableId")?;
            let mut initial = Vec::new();
            if let Some(table) = doc.table(tid) {
                for (fid_str, raw_val) in &cells {
                    if let Ok(fid) = fid_str.parse::<u64>()
                        && let Some(f) = table.field(fid)
                    {
                        initial.push((fid, json_to_cell_value(f, raw_val)));
                    }
                }
            }
            doc.add_records(tid, None, 1, &initial);
        }
        DbMutationInput::UpdateCell {
            table_id,
            record_id,
            field_id,
            value,
        } => {
            let tid = parse_u64_id(&table_id, "tableId")?;
            let rid = parse_u64_id(&record_id, "recordId")?;
            let fid = parse_u64_id(&field_id, "fieldId")?;
            let val = doc
                .table(tid)
                .and_then(|t| t.field(fid))
                .map(|f| json_to_cell_value(f, &value))
                .ok_or_else(|| BridgeError::new("not_found", "Field not found"))?;
            doc.set_cells(tid, vec![(rid, fid, val)]);
        }
        DbMutationInput::DeleteRecord {
            table_id,
            record_id,
        } => {
            let tid = parse_u64_id(&table_id, "tableId")?;
            let rid = parse_u64_id(&record_id, "recordId")?;
            doc.remove_records(tid, &[rid]);
        }
        DbMutationInput::MoveKanbanCard {
            table_id,
            stack_field_id,
            record_id,
            target_option_id,
        } => {
            let tid = parse_u64_id(&table_id, "tableId")?;
            let fid = parse_u64_id(&stack_field_id, "stackFieldId")?;
            let rid = parse_u64_id(&record_id, "recordId")?;
            let opt = match target_option_id {
                Some(s) if !s.trim().is_empty() => Some(parse_u64_id(&s, "targetOptionId")?),
                _ => None,
            };
            doc.move_kanban_card(tid, fid, rid, opt, None);
        }
        DbMutationInput::AddField {
            table_id,
            name,
            field_type,
            options,
        } => {
            let tid = parse_u64_id(&table_id, "tableId")?;
            let ty = FieldType::from_key(&field_type).unwrap_or(FieldType::Text);
            let mut opts = field::default_opts(ty);
            if ty.select() {
                for (idx, opt_name) in options.into_iter().enumerate() {
                    let clean = opt_name.trim().to_string();
                    if !clean.is_empty() {
                        opts.options.push(SelectOption {
                            id: doc.base.new_id(),
                            name: clean,
                            color: (idx % 10) as u8,
                        });
                    }
                }
            }
            doc.add_field(tid, None, name.trim(), ty, opts);
        }
        DbMutationInput::AddSelectOption {
            table_id,
            field_id,
            name,
            color,
        } => {
            let tid = parse_u64_id(&table_id, "tableId")?;
            let fid = parse_u64_id(&field_id, "fieldId")?;
            let new_opt_id = doc.base.new_id();
            if let Some(existing) = doc.table(tid).and_then(|t| t.field(fid)).cloned() {
                let mut updated = existing;
                let clean = name.trim().to_string();
                if !clean.is_empty() && updated.option_named(&clean).is_none() {
                    updated.opts.options.push(SelectOption {
                        id: new_opt_id,
                        name: clean,
                        color: color % 10,
                    });
                    doc.change_field(tid, updated);
                }
            }
        }
        DbMutationInput::AddView {
            table_id,
            kind,
            name,
        } => {
            let tid = parse_u64_id(&table_id, "tableId")?;
            let vk = parse_view_kind(&kind);
            doc.add_view(tid, vk, name.trim());
        }
        DbMutationInput::RenameTable { table_id, name } => {
            let tid = parse_u64_id(&table_id, "tableId")?;
            doc.rename_table(tid, name.trim());
        }
    }

    if !doc.dirty.is_clean() {
        sqlite::save(&path, &doc.base, &doc.dirty).map_err(BridgeError::from_anyhow)?;
    }
    let all = store.list();
    let entry = all
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| BridgeError::new("not_found", format!("Database {id} not found")))?;
    Ok(build_database_dto(store, entry, &doc.base))
}

pub fn list_versions(store: &Store, id: &str) -> BridgeResult<Vec<VersionDto>> {
    if !store.has(id) {
        return Err(BridgeError::new(
            "not_found",
            format!("Document {id} not found"),
        ));
    }
    if is_crypto_locked(store, id) {
        return Err(BridgeError::new("locked", "Encrypted document is locked"));
    }
    Ok(store
        .versions(id)
        .into_iter()
        .map(|v| VersionDto {
            name: v.name,
            ms: v.ms,
            size: v.size,
            label: v.label,
        })
        .collect())
}

pub fn get_version_diff(store: &Store, id: &str, name: &str) -> BridgeResult<Vec<DiffLineDto>> {
    if !store.has(id) {
        return Err(BridgeError::new(
            "not_found",
            format!("Document {id} not found"),
        ));
    }
    if is_crypto_locked(store, id) {
        return Err(BridgeError::new("locked", "Encrypted document is locked"));
    }
    let lines = store
        .version_diff(id, name, None)
        .map_err(BridgeError::from_anyhow)?;
    Ok(lines
        .into_iter()
        .map(|l| DiffLineDto {
            kind: match l.kind {
                diff::Kind::Same => "same".to_string(),
                diff::Kind::Added => "added".to_string(),
                diff::Kind::Removed => "removed".to_string(),
            },
            text: l.text,
        })
        .collect())
}

pub fn render_mermaid(source: &str, dark: bool, width: f32) -> BridgeResult<MermaidResultDto> {
    let palette = if dark {
        diagram::Palette {
            bg: "#16181c".to_string(),
            fg: "#e8eaed".to_string(),
            muted: "#9aa0a6".to_string(),
            line: "#7c8594".to_string(),
            surface: "#21252b".to_string(),
            surface_alt: "#282c34".to_string(),
            border: "#3c424d".to_string(),
            accent: "#60a5fa".to_string(),
            critical: "#f87171".to_string(),
            series: [
                "#60a5fa".to_string(),
                "#34d399".to_string(),
                "#fbbf24".to_string(),
                "#c084fc".to_string(),
                "#f472b6".to_string(),
                "#38bdf8".to_string(),
                "#fb923c".to_string(),
                "#a3e635".to_string(),
            ],
        }
    } else {
        diagram::Palette {
            bg: "#fcfbf8".to_string(),
            fg: "#1f2225".to_string(),
            muted: "#6b7075".to_string(),
            line: "#7a828c".to_string(),
            surface: "#f3f1eb".to_string(),
            surface_alt: "#eae7df".to_string(),
            border: "#d4d0c7".to_string(),
            accent: "#2f6fed".to_string(),
            critical: "#d83931".to_string(),
            series: [
                "#2f6fed".to_string(),
                "#0f8a5f".to_string(),
                "#c97a16".to_string(),
                "#7a4dd8".to_string(),
                "#d6456b".to_string(),
                "#0d86a8".to_string(),
                "#ba5a1e".to_string(),
                "#4d8a22".to_string(),
            ],
        }
    };

    let fills = if dark {
        [
            "#1e3a5f".to_string(),
            "#144533".to_string(),
            "#4c3614".to_string(),
            "#3b2358".to_string(),
            "#4f1f34".to_string(),
            "#123c4e".to_string(),
            "#4c2916".to_string(),
            "#2c4116".to_string(),
        ]
    } else {
        [
            "#e8f0fe".to_string(),
            "#e6f6ef".to_string(),
            "#fef4df".to_string(),
            "#f1ebfe".to_string(),
            "#fdebf0".to_string(),
            "#e5f5fa".to_string(),
            "#feefe5".to_string(),
            "#eff7e4".to_string(),
        ]
    };

    let style = diagram::Style {
        palette,
        fills,
        font: "sans-serif".to_string(),
        mono: "monospace".to_string(),
    };
    let frame = diagram::Frame {
        width: width.clamp(280., 1200.),
        today: (fdl_core::time::now_ms() / 86_400_000) as f64,
        split_emoji: true,
    };
    let measure: diagram::Measure = Rc::new(|text: &str, font: &diagram::TextFont| {
        let scale = if font.bold { 0.62 } else { 0.58 };
        text.chars()
            .map(|c| {
                let w = UnicodeWidthChar::width(c).unwrap_or(1);
                if w >= 2 { 1.0 } else { scale }
            })
            .sum::<f64>()
            * font.size
    });
    let drawn = diagram::draw(source, &style, frame, measure).map_err(|e| {
        BridgeError::new("parse_error", format!("Mermaid render failed: {e:?}"))
    })?;
    Ok(MermaidResultDto {
        svg: drawn.svg,
        width: drawn.width,
        height: drawn.height,
    })
}

pub fn save_asset(store: &Store, file_name: &str, base64_data: &str) -> BridgeResult<SavedAssetDto> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64_data.trim())
        .map_err(|e| BridgeError::new("invalid_arg", format!("Invalid base64: {e}")))?;
    if bytes.len() > 20 * 1024 * 1024 {
        return Err(BridgeError::new("invalid_arg", "Asset exceeds 20MB limit"));
    }
    let digest = Sha256::digest(&bytes);
    let mut hash16 = String::with_capacity(16);
    for b in &digest[..8] {
        let _ = write!(&mut hash16, "{b:02x}");
    }
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            e.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(12)
                .collect::<String>()
                .to_ascii_lowercase()
        })
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| "bin".to_string());
    let final_name = format!("{hash16}.{ext}");
    let assets_dir = store.top_dir().join(".assets");
    std::fs::create_dir_all(&assets_dir)
        .map_err(|e| BridgeError::new("io_error", format!("Creating .assets failed: {e}")))?;
    let dest = assets_dir.join(&final_name);
    if !dest.exists() {
        store::write_atomic(&dest, &bytes)
            .map_err(|e| BridgeError::new("io_error", format!("Writing asset failed: {e}")))?;
    }
    let rel_path = format!(".assets/{final_name}");
    let url = format!("/library/{}", encode_url_path(&rel_path));
    Ok(SavedAssetDto { rel_path, url })
}
