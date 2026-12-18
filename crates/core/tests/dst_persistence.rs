use fdl_core::model::*;
use fdl_core::store::Store;
use std::collections::BTreeMap;
use std::path::Path;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self { Self(seed.wrapping_add(0x9e37_79b9_7f4a_7c15)) }
    fn next(&mut self) -> u64 {
        let mut z = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        self.0 = z;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn pick(&mut self, n: usize) -> usize { (self.next() as usize) % n }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelDoc {
    title: String,
    body: String,
    markdown: bool,
    trashed: bool,
}

fn make_doc(title: &str, body: &str) -> Document {
    Document {
        title: RichText::plain(title),
        blocks: vec![Block::text(body)],
        ..Default::default()
    }
}

fn has_stray_temp(dir: &Path) -> Option<String> {
    fn walk(dir: &Path) -> Option<String> {
        for e in std::fs::read_dir(dir).ok()?.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".tmp") || name.contains(".tmp.") {
                return Some(p.display().to_string());
            }
            if p.is_dir() && let Some(hit) = walk(&p) {
                return Some(hit);
            }
        }
        None
    }
    walk(dir)
}

fn verify_model(store: &mut Store, model: &BTreeMap<String, ModelDoc>, seed: u64, step: usize) {
    let listed: BTreeMap<String, String> = store.list().into_iter().map(|e| (e.id, e.title)).collect();
    let expected_live: Vec<&String> = model.iter().filter(|(_, d)| !d.trashed).map(|(id, _)| id).collect();
    assert_eq!(listed.len(), expected_live.len(), "seed={seed} step={step} live count mismatch: listed={listed:?} model={model:?}");
    for (id, m) in model {
        if m.trashed {
            assert!(!listed.contains_key(id), "seed={seed} step={step} trashed doc {id} still listed");
            continue;
        }
        assert!(listed.contains_key(id), "seed={seed} step={step} live doc {id} missing from list");
        let loaded = store.load(id).unwrap_or_else(|e| panic!("seed={seed} step={step} load {id}: {e}"));
        assert_eq!(loaded.plain_text().trim(), m.body, "seed={seed} step={step} body mismatch for {id}");
        if !m.markdown {
            assert_eq!(loaded.title.text, m.title, "seed={seed} step={step} title mismatch for {id}");
        }
    }
}

fn run_single_seed(seed: u64) {
    let dir = fdl_core::vfs::TestDir::new(&format!("fdl-dst-{seed}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut rng = Rng::new(seed);
    let mut store = Store::open_at(dir.to_path_buf()).unwrap();
    let mut model: BTreeMap<String, ModelDoc> = BTreeMap::new();
    let mut seq = 0u64;

    for step in 0..12usize {
        let live_ids: Vec<String> = model.iter().filter(|(_, d)| !d.trashed).map(|(id, _)| id.clone()).collect();
        let trashed_ids: Vec<String> = model.iter().filter(|(_, d)| d.trashed).map(|(id, _)| id.clone()).collect();
        let op = if live_ids.is_empty() { 0 } else { rng.pick(10) };
        seq += 1;

        match op {
            0 | 1 => {
                let markdown = op == 1;
                let title = format!("Note-{seed}-{seq}");
                let body = format!("body-{seed}-{seq}");
                let doc = make_doc(&title, &body);
                let id = if markdown {
                    store.create_markdown(&doc, "").unwrap()
                } else {
                    store.create_from(&doc).unwrap()
                };
                model.insert(id, ModelDoc { title, body, markdown, trashed: false });
            }
            2 | 3 => {
                let id = live_ids[rng.pick(live_ids.len())].clone();
                let m = model.get_mut(&id).unwrap();
                let mut doc = store.load_for_edit(&id, false).unwrap();
                m.body = format!("edited-{seed}-{seq}");
                if !m.markdown {
                    m.title = format!("Edited-{seed}-{seq}");
                    doc.title = RichText::plain(&m.title);
                }
                doc.blocks = vec![Block::text(&m.body)];
                if op == 2 {
                    store.save(&id, &doc).unwrap();
                } else {
                    store.save_editor(&id, &doc).unwrap();
                }
            }
            4 => {
                let id = live_ids[rng.pick(live_ids.len())].clone();
                let new_title = format!("Renamed-{seed}-{seq}");
                store.rename(&id, &new_title).unwrap();
                model.get_mut(&id).unwrap().title = new_title;
            }
            5 => {
                let id = live_ids[rng.pick(live_ids.len())].clone();
                let m = model.get_mut(&id).unwrap();
                let target_md = !m.markdown;
                store.convert(&id, target_md).unwrap();
                m.markdown = target_md;
                let loaded = store.load(&id).unwrap();
                m.body = loaded.plain_text().trim().to_string();
                m.title = loaded.title.text;
            }
            6 => {
                let id = live_ids[rng.pick(live_ids.len())].clone();
                store.delete(&id, None).unwrap();
                model.get_mut(&id).unwrap().trashed = true;
            }
            7 if !trashed_ids.is_empty() => {
                let id = trashed_ids[rng.pick(trashed_ids.len())].clone();
                store.restore(&id).unwrap_or_else(|e| panic!("seed={seed} step={step} restore {id}: {e}"));
                model.get_mut(&id).unwrap().trashed = false;
            }
            8 => {
                let id = live_ids[rng.pick(live_ids.len())].clone();
                let draft_body = format!("unsaved-draft-{seed}-{seq}");
                let draft = make_doc(&model[&id].title, &draft_body);
                store.keep_unsaved(&id, &draft);
                let vers = store.versions(&id);
                assert!(!vers.is_empty(), "seed={seed} step={step} keep_unsaved produced no version");
                let vdoc = store.version_document(&id, &vers[0].name).unwrap();
                assert_eq!(vdoc.plain_text().trim(), draft_body);
            }
            _ => {
                let rec_title = format!("Recovered-{seed}-{seq}");
                let rec_body = format!("recovered-body-{seed}-{seq}");
                store.recover_later(&make_doc(&rec_title, &rec_body)).unwrap();
                drop(store);

                let format_path = dir.join(".ohmynote/format.json");
                let saved_format = std::fs::read(&format_path).unwrap();
                let bad = if step.is_multiple_of(2) {
                    br#"{"format": 999999, "id": "future"}"#.to_vec()
                } else {
                    b"{truncated".to_vec()
                };
                std::fs::write(&format_path, &bad).unwrap();
                assert!(Store::open_at(dir.to_path_buf()).is_err(), "seed={seed} step={step} must reject corrupt/future format");
                assert_eq!(std::fs::read(&format_path).unwrap(), bad, "seed={seed} step={step} must never overwrite format.json");
                std::fs::write(&format_path, &saved_format).unwrap();

                store = Store::open_at(dir.to_path_buf()).unwrap();
                let expected_rec_title = format!("{rec_title} (recovered copy)");
                let rec_entry = store.list().into_iter().find(|e| e.title == expected_rec_title && !model.contains_key(&e.id))
                    .unwrap_or_else(|| panic!("seed={seed} step={step} missing recovered doc {expected_rec_title}"));
                model.insert(rec_entry.id, ModelDoc { title: expected_rec_title, body: rec_body, markdown: false, trashed: false });

                drop(store);
                fdl_core::objects::settle(&dir);
                assert_eq!(has_stray_temp(&dir), None, "seed={seed} step={step} stray temp file");
                store = Store::open_at(dir.to_path_buf()).unwrap();
                verify_model(&mut store, &model, seed, step);
            }
        }
    }

    drop(store);
    let mut reopened = Store::open_at(dir.to_path_buf()).unwrap();
    verify_model(&mut reopened, &model, seed, 999);
    drop(reopened);
    fdl_core::objects::settle(&dir);
    assert_eq!(has_stray_temp(&dir), None, "seed={seed} stray temp at end");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dst_64_seeds_persistence_crash_recovery_and_format_faults() {
    let total: u64 = std::env::var("FDL_DST_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(64);
    let workers = 8u64.min(total.max(1));
    std::thread::scope(|s| {
        for w in 0..workers {
            s.spawn(move || {
                let mut seed = w;
                while seed < total {
                    run_single_seed(seed);
                    seed += workers;
                }
            });
        }
    });
}

fn run_two_handles_seed(seed: u64) {
    let dir = fdl_core::vfs::TestDir::new(&format!("fdl-dst-two-{seed}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut rng = Rng::new(seed + 10_000);
    let mut a = Store::open_at(dir.to_path_buf()).unwrap();
    let mut b = Store::open_at(dir.to_path_buf()).unwrap();
    let mut expected: BTreeMap<String, String> = BTreeMap::new();

    for step in 0..12usize {
        let body = format!("dual-{seed}-{step}");
        let title = format!("Dual-{seed}-{step}");
        let doc = make_doc(&title, &body);
        let id = if rng.pick(2) == 0 {
            a.create_from(&doc).unwrap()
        } else {
            b.create_from(&doc).unwrap()
        };
        expected.insert(id.clone(), body);

        if rng.pick(2) == 0 {
            let target = expected.keys().nth(rng.pick(expected.len())).unwrap().clone();
            let updated = format!("updated-{seed}-{step}");
            let s = if rng.pick(2) == 0 { &mut a } else { &mut b };
            let _ = s.list();
            if let Ok(mut d) = s.load_for_edit(&target, false) {
                d.blocks = vec![Block::text(&updated)];
                s.save(&target, &d).unwrap();
                expected.insert(target, updated);
            }
        }
    }

    drop(a);
    drop(b);
    fdl_core::objects::settle(&dir);
    let mut verify = Store::open_at(dir.to_path_buf()).unwrap();
    let listed: Vec<String> = verify.list().into_iter().map(|e| e.id).collect();
    assert_eq!(listed.len(), expected.len(), "seed={seed} expected {} docs got {}", expected.len(), listed.len());
    for (id, body) in &expected {
        let loaded = verify.load(id).unwrap();
        assert_eq!(loaded.plain_text().trim(), body.as_str(), "seed={seed} doc {id} lost update");
    }
    drop(verify);
    fdl_core::objects::settle(&dir);
    assert_eq!(has_stray_temp(&dir), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dst_two_handles_interleaved_saves_converge_without_data_loss() {
    std::thread::scope(|s| {
        for w in 0..4u64 {
            s.spawn(move || {
                let mut seed = w;
                while seed < 16 {
                    run_two_handles_seed(seed);
                    seed += 4;
                }
            });
        }
    });
}

#[test]
fn dst_failed_write_preserves_siblings_and_leaves_no_temp_files() {
    let dir = fdl_core::vfs::TestDir::new("fdl-dst-fault");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut store = Store::open_at(dir.to_path_buf()).unwrap();
    let keep_id = store.create_from(&make_doc("Keep", "safe-content")).unwrap();
    let doomed_id = store.create_from(&make_doc("Doomed", "initial")).unwrap();
    let doomed_path = store.file_path(&doomed_id).unwrap();

    std::fs::remove_file(&doomed_path).unwrap();
    std::fs::create_dir(&doomed_path).unwrap();
    std::fs::write(doomed_path.join("blocker"), b"x").unwrap();

    let err = store.save(&doomed_id, &make_doc("Doomed", "should-fail"));
    assert!(err.is_err(), "saving over a non-empty directory must fail");

    let keep_doc = store.load(&keep_id).unwrap();
    assert_eq!(keep_doc.plain_text().trim(), "safe-content");
    drop(store);
    fdl_core::objects::settle(&dir);
    assert_eq!(has_stray_temp(&dir), None);

    let _ = std::fs::remove_dir_all(&dir);
}
