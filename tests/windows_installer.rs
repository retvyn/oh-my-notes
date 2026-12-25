use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn sections(script: &str) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let mut current = String::new();
    for raw in script.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current = line[1..line.len() - 1].to_ascii_lowercase();
            continue;
        }
        map.entry(current.clone()).or_default().push(line.to_owned());
    }
    map
}

fn params(line: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let mut in_quotes = false;
        while i < bytes.len() {
            if bytes[i] == b'"' {
                in_quotes = !in_quotes;
            } else if bytes[i] == b';' && !in_quotes {
                break;
            }
            i += 1;
        }
        let part = line[start..i].trim();
        if let Some((k, v)) = part.split_once(':') {
            let v = v.trim();
            let v = v
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(v)
                .replace("\"\"", "\"");
            out.insert(k.trim().to_ascii_lowercase(), v);
        }
        i += 1;
    }
    out
}

fn setup_map(setup: &[String]) -> HashMap<String, String> {
    setup
        .iter()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect()
}

fn parse_define(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix("#define")?.trim_start();
    let mut parts = rest.splitn(2, char::is_whitespace);
    let name = parts.next()?.trim();
    let raw_val = parts.next()?.trim();
    if name.is_empty() || raw_val.is_empty() {
        return None;
    }
    let val = raw_val
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw_val);
    Some((name.to_owned(), val.to_owned()))
}

fn eval_defines(script: &str, preset: &[(&str, &str)]) -> Result<HashMap<String, String>, String> {
    let mut defs: HashMap<String, String> = preset
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    let mut cond_stack: Vec<(bool, bool)> = Vec::new();
    let active = |stack: &[(bool, bool)]| stack.iter().all(|(a, _)| *a);

    for raw in script.lines() {
        let line = raw.trim();
        if !line.starts_with('#') {
            continue;
        }
        if let Some(sym) = line.strip_prefix("#ifndef").map(str::trim) {
            let parent_active = active(&cond_stack);
            let taken = parent_active && !defs.contains_key(sym);
            cond_stack.push((taken, taken));
        } else if let Some(sym) = line.strip_prefix("#ifdef").map(str::trim) {
            let parent_active = active(&cond_stack);
            let taken = parent_active && defs.contains_key(sym);
            cond_stack.push((taken, taken));
        } else if let Some(expr) = line.strip_prefix("#if").map(str::trim) {
            let parent_active = active(&cond_stack);
            let taken = parent_active && eval_eq_expr(expr, &defs);
            cond_stack.push((taken, taken));
        } else if let Some(expr) = line.strip_prefix("#elif").map(str::trim) {
            let prev = cond_stack.pop().ok_or_else(|| "unmatched #elif".to_owned())?;
            let parent_active = active(&cond_stack);
            let taken = parent_active && !prev.1 && eval_eq_expr(expr, &defs);
            cond_stack.push((taken, prev.1 || taken));
        } else if line == "#else" {
            let prev = cond_stack.pop().ok_or_else(|| "unmatched #else".to_owned())?;
            let parent_active = active(&cond_stack);
            let taken = parent_active && !prev.1;
            cond_stack.push((taken, true));
        } else if line == "#endif" {
            cond_stack.pop().ok_or_else(|| "unmatched #endif".to_owned())?;
        } else if active(&cond_stack) {
            if let Some(err) = line.strip_prefix("#error").map(str::trim) {
                return Err(err.to_owned());
            }
            if let Some((k, v)) = parse_define(line) {
                defs.insert(k, v);
            }
        }
    }
    Ok(defs)
}

fn eval_eq_expr(expr: &str, defs: &HashMap<String, String>) -> bool {
    let Some((lhs, rhs)) = expr.split_once("==") else {
        return false;
    };
    let lval = defs.get(lhs.trim()).map(String::as_str).unwrap_or("");
    let rval = rhs.trim().trim_matches('"');
    lval == rval
}

fn expand_macros(template: &str, defs: &HashMap<String, String>) -> String {
    let mut out = template.to_owned();
    for (k, v) in defs {
        out = out.replace(&format!("{{#{k}}}"), v);
    }
    out
}

fn cargo_package_version(cargo_toml: &str) -> String {
    let mut in_package = false;
    for raw in cargo_toml.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_package = line == "[package]";
            continue;
        }
        if in_package
            && let Some(rest) = line.strip_prefix("version")
            && let Some((_, val)) = rest.split_once('=')
        {
            return val.trim().trim_matches('"').to_owned();
        }
    }
    panic!("missing [package].version in Cargo.toml");
}

fn resolve_iss_rel(base: &Path, win_rel: &str) -> PathBuf {
    let mut path = base.to_path_buf();
    for seg in win_rel.split(['\\', '/']) {
        match seg {
            "" | "." => {}
            ".." => {
                path.pop();
            }
            other => path.push(other),
        }
    }
    path
}

#[test]
fn windows_installer_tasks_control_start_menu_and_context_menu() {
    let script = include_str!("../packaging/windows/oh-my-notes.iss");
    let secs = sections(script);

    let setup = setup_map(secs.get("setup").expect("[Setup] section"));
    assert!(
        setup
            .get("useprevioustasks")
            .is_none_or(|v| !v.eq_ignore_ascii_case("no")),
        "upgrades must remember previous task selections"
    );

    let tasks: HashMap<String, HashMap<String, String>> = secs
        .get("tasks")
        .expect("[Tasks] section")
        .iter()
        .map(String::as_str)
        .map(params)
        .filter_map(|p| p.get("name").cloned().map(|n| (n, p)))
        .collect();
    for name in ["startmenu", "contextmenu", "addtopath"] {
        let task = tasks
            .get(name)
            .unwrap_or_else(|| panic!("missing [Tasks] entry {name:?}"));
        assert!(
            !task.get("description").map(String::as_str).unwrap_or("").is_empty(),
            "{name} needs a description"
        );
        let flags = task.get("flags").map(String::as_str).unwrap_or("");
        assert!(
            !flags.split_whitespace().any(|f| f.eq_ignore_ascii_case("unchecked")),
            "{name} must be checked by default to preserve existing behavior"
        );
    }
    let desktop = tasks.get("desktopicon").expect("missing [Tasks] entry desktopicon");
    assert!(
        desktop
            .get("flags")
            .is_some_and(|f| f.split_whitespace().any(|w| w.eq_ignore_ascii_case("unchecked"))),
        "desktopicon should remain unchecked by default"
    );

    for sec in ["icons", "installdelete", "registry"] {
        for row in secs
            .get(sec)
            .expect(sec)
            .iter()
            .map(String::as_str)
            .map(params)
        {
            if let Some(expr) = row.get("tasks") {
                for tok in expr.split_whitespace() {
                    if tok.eq_ignore_ascii_case("not")
                        || tok.eq_ignore_ascii_case("and")
                        || tok.eq_ignore_ascii_case("or")
                    {
                        continue;
                    }
                    assert!(
                        tasks.contains_key(tok),
                        "[{sec}] references undeclared task {tok:?} in {row:?}"
                    );
                }
            }
        }
    }

    let icons: Vec<_> = secs
        .get("icons")
        .expect("[Icons] section")
        .iter()
        .map(String::as_str)
        .map(params)
        .collect();
    let start_icon = icons
        .iter()
        .find(|p| p.get("name").is_some_and(|n| n == r"{userprograms}\Oh My Notes"))
        .expect("Start Menu shortcut in [Icons]");
    assert_eq!(start_icon.get("tasks").map(String::as_str), Some("startmenu"));
    assert_eq!(start_icon.get("check").map(String::as_str), Some("not IsStage"));

    let deletes: Vec<_> = secs
        .get("installdelete")
        .expect("[InstallDelete] section")
        .iter()
        .map(String::as_str)
        .map(params)
        .collect();
    assert!(
        deletes.iter().any(|p| {
            p.get("type").map(String::as_str) == Some("files")
                && p.get("name").map(String::as_str) == Some(r"{app}\oh_my_note.exe")
                && p.get("check").map(String::as_str) == Some("not IsStage")
        }),
        "upgrade must clean up legacy oh_my_note.exe"
    );
    assert!(
        deletes.iter().any(|p| {
            p.get("type").map(String::as_str) == Some("files")
                && p.get("name").map(String::as_str) == Some(r"{userprograms}\Oh My Notes.lnk")
                && p.get("tasks").map(String::as_str) == Some("not startmenu")
                && p.get("check").map(String::as_str) == Some("not IsStage")
        }),
        "unchecking startmenu on upgrade must remove existing Oh My Notes.lnk"
    );

    let regs: Vec<_> = secs
        .get("registry")
        .expect("[Registry] section")
        .iter()
        .map(String::as_str)
        .map(params)
        .collect();
    let ctx_regs: Vec<_> = regs
        .iter()
        .filter(|p| {
            p.get("subkey").is_some_and(|s| {
                s == r"Software\Classes\Directory\shell\OhMyNotes"
                    || s.starts_with(r"Software\Classes\Directory\shell\OhMyNotes\")
            })
        })
        .collect();
    assert!(
        ctx_regs.len() >= 4,
        "expected context menu write entries plus opt-out cleanup entry"
    );

    let writes: Vec<_> = ctx_regs
        .iter()
        .filter(|p| p.get("valuetype").map(String::as_str) != Some("none"))
        .collect();
    assert_eq!(
        writes.len(),
        3,
        "expected 3 registry write entries for Directory\\shell\\OhMyNotes"
    );
    for w in writes {
        assert_eq!(w.get("tasks").map(String::as_str), Some("contextmenu"));
        assert_eq!(w.get("check").map(String::as_str), Some("not IsStage"));
    }

    assert!(
        ctx_regs.iter().any(|p| {
            let flags: Vec<_> = p
                .get("flags")
                .map(String::as_str)
                .unwrap_or("")
                .split_whitespace()
                .collect();
            p.get("subkey").map(String::as_str)
                == Some(r"Software\Classes\Directory\shell\OhMyNotes")
                && p.get("valuetype").map(String::as_str) == Some("none")
                && flags.contains(&"deletekey")
                && flags.contains(&"dontcreatekey")
                && p.get("tasks").map(String::as_str) == Some("not contextmenu")
                && p.get("check").map(String::as_str) == Some("not IsStage")
        }),
        "unchecking contextmenu on upgrade must delete Software\\Classes\\Directory\\shell\\OhMyNotes"
    );
}

#[test]
fn windows_installer_appid_staging_and_swap_contract() {
    let script = include_str!("../packaging/windows/oh-my-notes.iss");
    let secs = sections(script);
    let setup = setup_map(secs.get("setup").expect("[Setup] section"));

    const GUID: &str = "8F3B4A7E-2D91-4C6A-B5E0-91A2F4C83D17";
    assert!(uuid::Uuid::parse_str(GUID).is_ok(), "AppId GUID must be a valid UUID");
    assert_eq!(
        setup.get("appid").map(String::as_str),
        Some(format!("{{{{{GUID}}}").as_str())
    );
    assert_eq!(setup.get("appname").map(String::as_str), Some("Oh My Notes"));
    assert_eq!(
        setup.get("apppublisherurl").map(String::as_str),
        Some("https://github.com/retvyn/oh-my-notes")
    );
    assert_eq!(setup.get("privilegesrequired").map(String::as_str), Some("lowest"));
    assert_eq!(setup.get("closeapplications").map(String::as_str), Some("yes"));
    assert_eq!(setup.get("restartapplications").map(String::as_str), Some("no"));
    assert_eq!(
        setup.get("uninstalldisplayicon").map(String::as_str),
        Some(r"{app}\oh_my_notes.exe")
    );
    assert_eq!(
        setup.get("architecturesallowed").map(String::as_str),
        Some("{#InnoArch}")
    );
    assert_eq!(
        setup.get("architecturesinstallin64bitmode").map(String::as_str),
        Some("{#InnoArch}")
    );
    let out_tmpl = setup
        .get("outputbasefilename")
        .expect("[Setup] OutputBaseFilename");

    let default_defs = eval_defines(script, &[]).expect("default preprocessor evaluation");
    let pkg_version = cargo_package_version(include_str!("../Cargo.toml"));
    let core_version = cargo_package_version(include_str!("../crates/core/Cargo.toml"));
    assert_eq!(pkg_version, core_version, "root and core Cargo.toml versions must match");
    assert_eq!(
        default_defs.get("AppVersion").map(String::as_str),
        Some(pkg_version.as_str()),
        "default AppVersion must match Cargo.toml version {pkg_version}"
    );
    assert_eq!(default_defs.get("AppArch").map(String::as_str), Some("x64"));
    assert_eq!(
        default_defs.get("InnoArch").map(String::as_str),
        Some("x64compatible")
    );
    let reg_ver: u32 = default_defs
        .get("Registration")
        .expect("#define Registration")
        .parse()
        .expect("Registration must be a positive integer");
    assert!(reg_ver >= 1);
    assert_eq!(
        expand_macros(out_tmpl, &default_defs),
        format!("oh-my-notes-{pkg_version}-windows-x64-setup")
    );

    let arm64_defs =
        eval_defines(script, &[("AppArch", "arm64")]).expect("arm64 preprocessor evaluation");
    assert_eq!(arm64_defs.get("InnoArch").map(String::as_str), Some("arm64"));
    assert_eq!(
        expand_macros(out_tmpl, &arm64_defs),
        format!("oh-my-notes-{pkg_version}-windows-arm64-setup")
    );

    assert!(
        eval_defines(script, &[("AppArch", "x86")]).is_err(),
        "unsupported AppArch must trigger #error"
    );

    for key in [
        "uninstallable",
        "createuninstallregkey",
        "changesassociations",
        "changesenvironment",
    ] {
        assert_eq!(
            setup.get(key).map(String::as_str),
            Some("not IsStage"),
            "[Setup] {key} must guard /STAGE=1"
        );
    }

    for section in ["icons", "registry", "installdelete"] {
        let rows: Vec<_> = secs
            .get(section)
            .unwrap_or_else(|| panic!("missing [{section}]"))
            .iter()
            .map(String::as_str)
            .map(params)
            .collect();
        assert!(!rows.is_empty(), "[{section}] must not be empty");
        for row in rows {
            assert_eq!(
                row.get("check").map(String::as_str),
                Some("not IsStage"),
                "[{section}] entry must carry Check: not IsStage: {row:?}"
            );
        }
    }

    let uninst: Vec<_> = secs
        .get("uninstalldelete")
        .expect("[UninstallDelete] section")
        .iter()
        .map(String::as_str)
        .map(params)
        .collect();
    assert!(
        uninst.iter().any(|p| {
            p.get("type").map(String::as_str) == Some("files")
                && p.get("name").map(String::as_str) == Some(r"{app}\registration")
        }),
        "[UninstallDelete] must remove {{app}}\\registration"
    );
    assert!(
        uninst.iter().any(|p| {
            p.get("type").map(String::as_str) == Some("filesandordirs")
                && p.get("name").map(String::as_str) == Some(r"{app}\.update-old-*")
        }),
        "[UninstallDelete] must remove {{app}}\\.update-old-*"
    );

    let run: Vec<_> = secs
        .get("run")
        .expect("[Run] section")
        .iter()
        .map(String::as_str)
        .map(params)
        .collect();
    assert!(
        run.iter().any(|p| {
            p.get("filename").map(String::as_str) == Some(r"{app}\oh_my_notes.exe")
                && p.get("check").map(String::as_str) == Some("not IsStage")
                && p.get("flags")
                    .is_some_and(|f| f.split_whitespace().any(|w| w == "skipifsilent"))
        }),
        "[Run] must keep interactive postinstall launch gated on not IsStage"
    );
    assert!(
        run.iter().any(|p| {
            p.get("filename").map(String::as_str) == Some(r"{app}\oh_my_notes.exe")
                && p.get("check").map(String::as_str) == Some("IsUpdate")
                && p.get("flags")
                    .is_some_and(|f| f.split_whitespace().any(|w| w == "nowait"))
        }),
        "[Run] must relaunch oh_my_notes.exe when /UPDATE=1"
    );

    let code = secs.get("code").expect("[Code] section").join("\n");
    for decl in [
        "function IsUpdate: Boolean;",
        "function IsStage: Boolean;",
        "procedure AddToPath(Dir: String);",
        "procedure RemoveFromPath(Dir: String);",
        "procedure CurStepChanged(CurStep: TSetupStep);",
        "procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);",
    ] {
        assert!(code.contains(decl), "[Code] missing expected Pascal declaration: {decl}");
    }
    assert!(
        code.contains("ExpandConstant('{param:STAGE|0}') = '1'"),
        "[Code] IsStage must read /STAGE=1"
    );
    assert!(
        code.contains("ExpandConstant('{param:UPDATE|0}') = '1'"),
        "[Code] IsUpdate must read /UPDATE=1"
    );
    let reg_pos = code
        .find(r"SaveStringToFile(ExpandConstant('{app}\registration'), '{#Registration}'")
        .expect("writes {app}\\registration using {#Registration}");
    let stage_exit = code
        .find("if IsStage then exit;")
        .expect("CurStepChanged exits early on IsStage");
    assert!(
        reg_pos < stage_exit,
        "{{app}}\\registration must be written before IsStage exits so staged swaps verify registration"
    );
}

#[test]
fn windows_installer_ships_core_binaries_assets_and_registers_url_schemes() {
    let script = include_str!("../packaging/windows/oh-my-notes.iss");
    let secs = sections(script);
    let setup = setup_map(secs.get("setup").expect("[Setup] section"));
    let iss_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("packaging")
        .join("windows");

    for key in ["setupiconfile", "wizardsmallimagefile"] {
        let rel = setup
            .get(key)
            .unwrap_or_else(|| panic!("[Setup] missing {key}"));
        let full = resolve_iss_rel(&iss_dir, rel);
        assert!(
            full.is_file(),
            "[Setup] {key}={rel:?} does not exist at {}",
            full.display()
        );
    }

    let files: Vec<_> = secs
        .get("files")
        .expect("[Files] section")
        .iter()
        .map(String::as_str)
        .map(params)
        .collect();
    for expected in [
        r"{#AppSource}\oh_my_notes.exe",
        r"{#AppSource}\omn.exe",
        r"{#AppSource}\vcruntime140.dll",
        r"..\..\LICENSE",
    ] {
        assert!(
            files.iter().any(|p| {
                p.get("source").map(String::as_str) == Some(expected)
                    && p.get("destdir").map(String::as_str) == Some("{app}")
            }),
            "[Files] missing {expected} -> {{app}}"
        );
    }
    for row in &files {
        let src = row.get("source").expect("[Files] Source");
        if !src.contains("{#") {
            let full = resolve_iss_rel(&iss_dir, src);
            assert!(
                full.is_file(),
                "[Files] static source {src:?} missing at {}",
                full.display()
            );
        }
    }

    let regs: Vec<_> = secs
        .get("registry")
        .expect("[Registry] section")
        .iter()
        .map(String::as_str)
        .map(params)
        .collect();
    for scheme in [fdl_core::app_url::SCHEME, fdl_core::app_url::LEGACY_SCHEME] {
        let root_key = format!(r"Software\Classes\{scheme}");
        let icon_key = format!(r"Software\Classes\{scheme}\DefaultIcon");
        let cmd_key = format!(r"Software\Classes\{scheme}\shell\open\command");
        assert!(
            regs.iter().any(|p| {
                p.get("subkey").map(String::as_str) == Some(root_key.as_str())
                    && p.get("valuetype").map(String::as_str) == Some("string")
                    && p.get("valuename").map(String::as_str) == Some("")
                    && p.get("valuedata").is_some_and(|v| !v.is_empty())
                    && p.get("flags")
                        .is_some_and(|f| f.split_whitespace().any(|w| w == "uninsdeletekey"))
            }),
            "[Registry] must register {scheme} URL class"
        );
        assert!(
            regs.iter().any(|p| {
                p.get("subkey").map(String::as_str) == Some(root_key.as_str())
                    && p.get("valuetype").map(String::as_str) == Some("string")
                    && p.get("valuename").map(String::as_str) == Some("URL Protocol")
                    && p.get("valuedata").map(String::as_str) == Some("")
            }),
            "[Registry] must mark {scheme} as URL Protocol"
        );
        assert!(
            regs.iter().any(|p| {
                p.get("subkey").map(String::as_str) == Some(icon_key.as_str())
                    && p.get("valuedata").map(String::as_str) == Some(r"{app}\oh_my_notes.exe,0")
            }),
            "[Registry] must register {scheme} DefaultIcon"
        );
        assert!(
            regs.iter().any(|p| {
                p.get("subkey").map(String::as_str) == Some(cmd_key.as_str())
                    && p.get("valuedata").map(String::as_str)
                        == Some(r#""{app}\oh_my_notes.exe" "%1""#)
            }),
            "[Registry] must register {scheme} open command"
        );
    }

    for ext in [".md", ".markdown", ".mdz"] {
        let progid_key = format!(r"Software\Classes\{ext}\OpenWithProgids");
        assert!(
            regs.iter().any(|p| {
                p.get("subkey").map(String::as_str) == Some(progid_key.as_str())
                    && p.get("valuename").map(String::as_str) == Some("OhMyNotes.Markdown")
            }),
            "[Registry] must register OpenWithProgids for {ext}"
        );
        assert!(
            regs.iter().any(|p| {
                p.get("subkey").map(String::as_str)
                    == Some(r"Software\Classes\Applications\oh_my_notes.exe\SupportedTypes")
                    && p.get("valuename").map(String::as_str) == Some(ext)
            }),
            "[Registry] must register SupportedTypes for {ext}"
        );
    }

    for run_name in ["Oh My Notes", "Oh My Note"] {
        assert!(
            regs.iter().any(|p| {
                let flags: Vec<_> = p
                    .get("flags")
                    .map(String::as_str)
                    .unwrap_or("")
                    .split_whitespace()
                    .collect();
                p.get("subkey").map(String::as_str)
                    == Some(r"Software\Microsoft\Windows\CurrentVersion\Run")
                    && p.get("valuetype").map(String::as_str) == Some("none")
                    && p.get("valuename").map(String::as_str) == Some(run_name)
                    && flags.contains(&"uninsdeletevalue")
                    && flags.contains(&"dontcreatekey")
            }),
            "[Registry] must clean up Run autostart value {run_name:?} on uninstall only"
        );
    }
}
