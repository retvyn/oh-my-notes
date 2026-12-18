use std::collections::HashMap;

fn sections(script: &str) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let mut current = String::new();
    for raw in script.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') { continue }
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
            if bytes[i] == b'"' { in_quotes = !in_quotes; }
            else if bytes[i] == b';' && !in_quotes { break }
            i += 1;
        }
        let part = line[start..i].trim();
        if let Some((k, v)) = part.split_once(':') {
            let v = v.trim();
            let v = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(v).replace("\"\"", "\"");
            out.insert(k.trim().to_ascii_lowercase(), v);
        }
        i += 1;
    }
    out
}

#[test]
fn windows_installer_tasks_control_start_menu_and_context_menu() {
    let script = include_str!("../packaging/windows/oh-my-notes.iss");
    let secs = sections(script);

    let setup = secs.get("setup").expect("[Setup] section");
    assert!(!setup.iter().any(|l| l.to_ascii_lowercase().replace(' ', "") == "useprevioustasks=no"),
        "upgrades must remember previous task selections");

    let tasks: HashMap<String, HashMap<String, String>> = secs.get("tasks").expect("[Tasks] section")
        .iter().map(String::as_str).map(params)
        .filter_map(|p| p.get("name").cloned().map(|n| (n, p))).collect();
    for name in ["startmenu", "contextmenu"] {
        let task = tasks.get(name).unwrap_or_else(|| panic!("missing [Tasks] entry {name:?}"));
        assert!(!task.get("description").map(String::as_str).unwrap_or("").is_empty(), "{name} needs a description");
        let flags = task.get("flags").map(String::as_str).unwrap_or("");
        assert!(!flags.split_whitespace().any(|f| f.eq_ignore_ascii_case("unchecked")),
            "{name} must be checked by default to preserve existing behavior");
    }

    let icons: Vec<_> = secs.get("icons").expect("[Icons] section").iter().map(String::as_str).map(params).collect();
    let start_icon = icons.iter().find(|p| p.get("name").is_some_and(|n| n == r"{userprograms}\Oh My Notes"))
        .expect("Start Menu shortcut in [Icons]");
    assert_eq!(start_icon.get("tasks").map(String::as_str), Some("startmenu"));
    assert_eq!(start_icon.get("check").map(String::as_str), Some("not IsStage"));

    let deletes: Vec<_> = secs.get("installdelete").expect("[InstallDelete] section").iter().map(String::as_str).map(params).collect();
    assert!(deletes.iter().any(|p|
        p.get("type").map(String::as_str) == Some("files")
        && p.get("name").map(String::as_str) == Some(r"{app}\oh_my_note.exe")
        && p.get("check").map(String::as_str) == Some("not IsStage")
    ), "upgrade must clean up legacy oh_my_note.exe");
    assert!(deletes.iter().any(|p|
        p.get("type").map(String::as_str) == Some("files")
        && p.get("name").map(String::as_str) == Some(r"{userprograms}\Oh My Notes.lnk")
        && p.get("tasks").map(String::as_str) == Some("not startmenu")
        && p.get("check").map(String::as_str) == Some("not IsStage")
    ), "unchecking startmenu on upgrade must remove existing Oh My Notes.lnk");

    let regs: Vec<_> = secs.get("registry").expect("[Registry] section").iter().map(String::as_str).map(params).collect();
    let ctx_regs: Vec<_> = regs.iter().filter(|p|
        p.get("subkey").is_some_and(|s| s == r"Software\Classes\Directory\shell\OhMyNotes" || s.starts_with(r"Software\Classes\Directory\shell\OhMyNotes\"))
    ).collect();
    assert!(ctx_regs.len() >= 4, "expected context menu write entries plus opt-out cleanup entry");

    let writes: Vec<_> = ctx_regs.iter().filter(|p| p.get("valuetype").map(String::as_str) != Some("none")).collect();
    assert_eq!(writes.len(), 3, "expected 3 registry write entries for Directory\\shell\\OhMyNotes");
    for w in writes {
        assert_eq!(w.get("tasks").map(String::as_str), Some("contextmenu"));
        assert_eq!(w.get("check").map(String::as_str), Some("not IsStage"));
    }

    assert!(ctx_regs.iter().any(|p| {
        let flags: Vec<_> = p.get("flags").map(String::as_str).unwrap_or("").split_whitespace().collect();
        p.get("subkey").map(String::as_str) == Some(r"Software\Classes\Directory\shell\OhMyNotes")
            && p.get("valuetype").map(String::as_str) == Some("none")
            && flags.contains(&"deletekey")
            && flags.contains(&"dontcreatekey")
            && p.get("tasks").map(String::as_str) == Some("not contextmenu")
            && p.get("check").map(String::as_str) == Some("not IsStage")
    }), "unchecking contextmenu on upgrade must delete Software\\Classes\\Directory\\shell\\OhMyNotes");
}

fn setup_map(setup: &[String]) -> HashMap<String, String> {
    setup.iter().filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect()
}

#[test]
fn windows_installer_and_updater_share_appid_guid_and_swap_contract() {
    let script = include_str!("../packaging/windows/oh-my-notes.iss");
    let updater = include_str!("../src/update.rs");
    let secs = sections(script);
    let setup = setup_map(secs.get("setup").expect("[Setup] section"));

    const GUID: &str = "8F3B4A7E-2D91-4C6A-B5E0-91A2F4C83D17";
    assert_eq!(setup.get("appid").map(String::as_str), Some(format!("{{{{{GUID}}}").as_str()));
    assert!(
        updater.contains(&format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{{{GUID}}}_is1")),
        "src/update.rs must update the exact Inno Setup Uninstall registry key for AppId {GUID}"
    );
    assert_eq!(setup.get("apppublisherurl").map(String::as_str), Some("https://github.com/retvyn/oh-my-notes"));
    assert_eq!(setup.get("architecturesallowed").map(String::as_str), Some("{#InnoArch}"));
    assert_eq!(setup.get("architecturesinstallin64bitmode").map(String::as_str), Some("{#InnoArch}"));
    assert_eq!(setup.get("outputbasefilename").map(String::as_str), Some("oh-my-notes-{#AppVersion}-windows-{#AppArch}-setup"));
    assert!(script.contains("#define AppArch \"x64\""), "packaging/windows/oh-my-notes.iss must default AppArch to x64");
    assert!(script.contains("#if AppArch == \"arm64\"") && script.contains("#define InnoArch \"arm64\""), "packaging/windows/oh-my-notes.iss must support arm64");
    assert!(script.contains("#elif AppArch == \"x64\"") && script.contains("#define InnoArch \"x64compatible\""), "packaging/windows/oh-my-notes.iss must support x64compatible");
    assert!(updater.contains("Some(\"windows-x64\")"), "src/update.rs must identify windows-x64");
    assert!(updater.contains("Some(\"windows-arm64\")"), "src/update.rs must identify windows-arm64");
    assert!(updater.contains("oh-my-notes-{version}-{platform}-setup.exe"));

    for key in ["uninstallable", "createuninstallregkey", "changesassociations", "changesenvironment"] {
        assert_eq!(setup.get(key).map(String::as_str), Some("not IsStage"), "[Setup] {key} must guard /STAGE=1");
    }

    for section in ["icons", "registry", "installdelete"] {
        let rows: Vec<_> = secs.get(section).unwrap_or_else(|| panic!("missing [{section}]"))
            .iter().map(String::as_str).map(params).collect();
        assert!(!rows.is_empty(), "[{section}] must not be empty");
        for row in rows {
            assert_eq!(row.get("check").map(String::as_str), Some("not IsStage"),
                "[{section}] entry must carry Check: not IsStage: {row:?}");
        }
    }

    let uninst: Vec<_> = secs.get("uninstalldelete").expect("[UninstallDelete] section")
        .iter().map(String::as_str).map(params).collect();
    assert!(uninst.iter().any(|p|
        p.get("type").map(String::as_str) == Some("files")
        && p.get("name").map(String::as_str) == Some(r"{app}\registration")
    ), "[UninstallDelete] must remove {{app}}\\registration");
    assert!(uninst.iter().any(|p|
        p.get("type").map(String::as_str) == Some("filesandordirs")
        && p.get("name").map(String::as_str) == Some(r"{app}\.update-old-*")
    ), "[UninstallDelete] must remove {{app}}\\.update-old-*");
    assert!(updater.contains(".update-old-"), "src/update.rs must use .update-old- prefix");
    assert!(updater.contains(r#""registration""#), "src/update.rs must compare registration marker");

    let run: Vec<_> = secs.get("run").expect("[Run] section").iter().map(String::as_str).map(params).collect();
    assert!(run.iter().any(|p|
        p.get("filename").map(String::as_str) == Some(r"{app}\oh_my_notes.exe")
        && p.get("check").map(String::as_str) == Some("not IsStage")
        && p.get("flags").is_some_and(|f| f.split_whitespace().any(|w| w == "skipifsilent"))
    ), "[Run] must keep interactive postinstall launch gated on not IsStage");
    assert!(run.iter().any(|p|
        p.get("filename").map(String::as_str) == Some(r"{app}\oh_my_notes.exe")
        && p.get("check").map(String::as_str) == Some("IsUpdate")
        && p.get("flags").is_some_and(|f| f.split_whitespace().any(|w| w == "nowait"))
    ), "[Run] must relaunch oh_my_notes.exe when /UPDATE=1");
    assert!(updater.contains("\"/STAGE=1\""), "src/update.rs must pass /STAGE=1");
    assert!(updater.contains("\"/UPDATE=1\""), "src/update.rs must pass /UPDATE=1");

    let code = secs.get("code").expect("[Code] section").join("\n");
    assert!(code.contains("ExpandConstant('{param:STAGE|0}') = '1'"), "[Code] IsStage must read /STAGE=1");
    assert!(code.contains("ExpandConstant('{param:UPDATE|0}') = '1'"), "[Code] IsUpdate must read /UPDATE=1");
    let reg_pos = code.find(r"SaveStringToFile(ExpandConstant('{app}\registration')").expect("writes {app}\\registration");
    let stage_exit = code.find("if IsStage then exit;").expect("CurStepChanged exits early on IsStage");
    assert!(reg_pos < stage_exit, "{{app}}\\registration must be written before IsStage exits so staged swaps verify registration");
}

#[test]
fn windows_installer_ships_core_binaries_and_registers_url_scheme() {
    let script = include_str!("../packaging/windows/oh-my-notes.iss");
    let secs = sections(script);

    let files: Vec<_> = secs.get("files").expect("[Files] section").iter().map(String::as_str).map(params).collect();
    for expected in [r"{#AppSource}\oh_my_notes.exe", r"{#AppSource}\omn.exe", r"{#AppSource}\vcruntime140.dll", r"..\..\LICENSE"] {
        assert!(files.iter().any(|p|
            p.get("source").map(String::as_str) == Some(expected)
            && p.get("destdir").map(String::as_str) == Some("{app}")
        ), "[Files] missing {expected} -> {{app}}");
    }

    let regs: Vec<_> = secs.get("registry").expect("[Registry] section").iter().map(String::as_str).map(params).collect();
    for scheme in ["ohmynotes", "ohmynote"] {
        let root_key = format!(r"Software\Classes\{scheme}");
        let icon_key = format!(r"Software\Classes\{scheme}\DefaultIcon");
        let cmd_key = format!(r"Software\Classes\{scheme}\shell\open\command");
        assert!(regs.iter().any(|p|
            p.get("subkey").map(String::as_str) == Some(root_key.as_str())
            && p.get("valuetype").map(String::as_str) == Some("string")
            && p.get("valuename").map(String::as_str) == Some("")
            && p.get("valuedata").is_some_and(|v| !v.is_empty())
            && p.get("flags").is_some_and(|f| f.split_whitespace().any(|w| w == "uninsdeletekey"))
        ), "[Registry] must register {scheme} URL class");
        assert!(regs.iter().any(|p|
            p.get("subkey").map(String::as_str) == Some(root_key.as_str())
            && p.get("valuetype").map(String::as_str) == Some("string")
            && p.get("valuename").map(String::as_str) == Some("URL Protocol")
            && p.get("valuedata").map(String::as_str) == Some("")
        ), "[Registry] must mark {scheme} as URL Protocol");
        assert!(regs.iter().any(|p|
            p.get("subkey").map(String::as_str) == Some(icon_key.as_str())
            && p.get("valuedata").map(String::as_str) == Some(r"{app}\oh_my_notes.exe,0")
        ), "[Registry] must register {scheme} DefaultIcon");
        assert!(regs.iter().any(|p|
            p.get("subkey").map(String::as_str) == Some(cmd_key.as_str())
            && p.get("valuedata").map(String::as_str) == Some(r#""{app}\oh_my_notes.exe" "%1""#)
        ), "[Registry] must register {scheme} open command");
    }

    let cargo = include_str!("../Cargo.toml");
    let pkg_version = cargo.lines().find_map(|l| l.trim().strip_prefix("version = "))
        .map(|v| v.trim().trim_matches('"')).expect("Cargo.toml version");
    assert!(script.contains(&format!("#define AppVersion \"{pkg_version}\"")),
        "packaging/windows/oh-my-notes.iss default AppVersion must match Cargo.toml version {pkg_version}");
}
