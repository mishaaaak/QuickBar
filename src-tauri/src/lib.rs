use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{
    AppHandle, Emitter, Manager, WindowEvent,
    menu::{CheckMenuItem, Menu, MenuItem},
    tray::TrayIconBuilder,
};
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LauncherCommand {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    target: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    discovered: bool,
    #[serde(default)]
    icon: Option<String>,
}

fn data_path(file_name: &str) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let directory = exe
        .parent()
        .ok_or_else(|| "Could not determine the executable directory".to_string())?;
    Ok(directory.join(file_name))
}

fn starter_commands() -> Vec<LauncherCommand> {
    vec![
        LauncherCommand {
            name: "Notepad".into(),
            kind: "app".into(),
            target: "notepad.exe".into(),
            description: "Open Notepad".into(),
            args: vec![],
            discovered: false,
            icon: None,
        },
        LauncherCommand {
            name: "VS Code - QuickBar".into(),
            kind: "vscode".into(),
            target: "C:\\QuickBar".into(),
            description: "Open this project in VS Code".into(),
            args: vec![],
            discovered: false,
            icon: None,
        },
        LauncherCommand {
            name: "GitHub".into(),
            kind: "url".into(),
            target: "https://github.com".into(),
            description: "Open GitHub in your browser".into(),
            args: vec![],
            discovered: false,
            icon: None,
        },
        LauncherCommand {
            name: "Downloads".into(),
            kind: "folder".into(),
            target: "%USERPROFILE%\\Downloads".into(),
            description: "Open your Downloads folder".into(),
            args: vec![],
            discovered: false,
            icon: None,
        },
        LauncherCommand {
            name: "Open QuickBar folder".into(),
            kind: "folder".into(),
            target: "C:\\QuickBar".into(),
            description: "Browse the project files".into(),
            args: vec![],
            discovered: false,
            icon: None,
        },
        LauncherCommand {
            name: "Network info".into(),
            kind: "shell".into(),
            target: "ipconfig".into(),
            description: "Run ipconfig in a detached terminal".into(),
            args: vec![],
            discovered: false,
            icon: None,
        },
    ]
}

fn ensure_commands_file() -> Result<PathBuf, String> {
    let path = data_path("commands.json")?;
    if !path.exists() {
        let contents =
            serde_json::to_string_pretty(&starter_commands()).map_err(|error| error.to_string())?;
        fs::write(&path, contents).map_err(|error| error.to_string())?;
    }
    Ok(path)
}

fn builtin_commands() -> Vec<LauncherCommand> {
    [
        ("Lock PC / Заблокировать ПК", "Lock Windows session", "lock"),
        ("Sleep / Сон", "Put Windows to sleep", "sleep"),
        (
            "Empty Recycle Bin / Очистить корзину",
            "Permanently remove Recycle Bin contents",
            "trash",
        ),
    ]
    .into_iter()
    .map(|(name, description, target)| LauncherCommand {
        name: name.to_string(),
        kind: "builtin".to_string(),
        target: target.to_string(),
        description: description.to_string(),
        args: Vec::new(),
        discovered: false,
        icon: None,
    })
    .collect()
}

#[tauri::command]
fn load_commands() -> Result<Vec<LauncherCommand>, String> {
    let path = ensure_commands_file()?;
    let contents = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let mut commands: Vec<LauncherCommand> = serde_json::from_str(&contents)
        .map_err(|error| format!("Invalid commands.json: {error}"))?;
    commands.extend(discover_start_menu_apps()?);
    commands.extend(builtin_commands());
    if let Err(error) = populate_app_icons(&mut commands) {
        eprintln!("QuickBar could not cache app icons: {error}");
    }

    let mut names = HashSet::new();
    let mut merged: Vec<LauncherCommand> = Vec::with_capacity(commands.len());
    for mut command in commands {
        let normalized_name = command.name.to_lowercase();
        if !names.insert(normalized_name) {
            if let Some(existing) = merged
                .iter_mut()
                .find(|existing| existing.name.eq_ignore_ascii_case(&command.name))
                && existing.icon.is_none()
            {
                existing.icon = command.icon.take();
            }
            continue;
        }
        merged.push(command);
    }
    Ok(merged)
}

fn discover_start_menu_apps() -> Result<Vec<LauncherCommand>, String> {
    #[cfg(target_os = "windows")]
    {
        let program_data =
            std::env::var("PROGRAMDATA").unwrap_or_else(|_| "C:\\ProgramData".to_string());
        let mut roots =
            vec![PathBuf::from(program_data).join("Microsoft\\Windows\\Start Menu\\Programs")];
        if let Some(app_data) = std::env::var_os("APPDATA") {
            roots.push(PathBuf::from(app_data).join("Microsoft\\Windows\\Start Menu\\Programs"));
        }

        let mut apps = Vec::new();
        let mut names = HashSet::new();
        for root in roots {
            if !root.exists() {
                continue;
            }
            for entry in WalkDir::new(&root) {
                let entry = entry.map_err(|error| format!("Could not scan Start Menu: {error}"))?;
                if !entry.file_type().is_file()
                    || !entry
                        .path()
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
                {
                    continue;
                }
                let Some(name) = entry.path().file_stem().and_then(|name| name.to_str()) else {
                    continue;
                };
                let normalized = name.to_lowercase();
                if ["uninstall", "help", "readme"]
                    .iter()
                    .any(|excluded| normalized.contains(excluded))
                    || !names.insert(normalized)
                {
                    continue;
                }
                let shortcut_path = entry.path().to_path_buf();
                apps.push(LauncherCommand {
                    name: name.to_string(),
                    kind: "app".to_string(),
                    target: shortcut_path.to_string_lossy().into_owned(),
                    description: "Installed app".to_string(),
                    args: vec![],
                    discovered: true,
                    icon: None,
                });
            }
        }
        return Ok(apps);
    }

    #[cfg(not(target_os = "windows"))]
    {
        Ok(Vec::new())
    }
}

#[derive(Serialize)]
struct IconJob {
    source: String,
    is_shortcut: bool,
    output: String,
}

fn populate_app_icons(apps: &mut [LauncherCommand]) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| "LOCALAPPDATA is not set".to_string())?;
        let cache_dir = PathBuf::from(local_app_data)
            .join("QuickBar")
            .join("icons_v2");
        fs::create_dir_all(&cache_dir).map_err(|error| error.to_string())?;

        let mut icon_paths = Vec::with_capacity(apps.len());
        let mut jobs = Vec::new();
        for app in apps.iter() {
            let (source, is_shortcut) = match app.kind.as_str() {
                "app" | "exe" if app.discovered => (app.target.clone(), true),
                "app" | "exe" => (expand_environment(&app.target), false),
                "vscode" => ("code".to_string(), false),
                _ => {
                    icon_paths.push(None);
                    continue;
                }
            };
            let cache_path =
                cache_dir.join(format!("{:016x}.png", icon_cache_key(&source, is_shortcut)));
            let has_cached_icon = fs::metadata(&cache_path)
                .map(|metadata| metadata.len() > 0)
                .unwrap_or(false);
            if !has_cached_icon {
                if cache_path.exists() {
                    fs::remove_file(&cache_path).map_err(|error| error.to_string())?;
                }
                jobs.push(IconJob {
                    source,
                    is_shortcut,
                    output: cache_path.to_string_lossy().into_owned(),
                });
            }
            icon_paths.push(Some(cache_path));
        }
        if !jobs.is_empty() {
            if let Err(error) = extract_app_icons(&jobs) {
                eprintln!("QuickBar icon extraction failed: {error}");
            }
        }

        for (app, icon_path) in apps.iter_mut().zip(icon_paths) {
            if let Some(icon_path) = icon_path.filter(|path| {
                fs::metadata(path)
                    .map(|metadata| metadata.len() > 0)
                    .unwrap_or(false)
            }) {
                let bytes = fs::read(icon_path).map_err(|error| error.to_string())?;
                app.icon = Some(format!("data:image/png;base64,{}", BASE64.encode(bytes)));
            }
        }
        return Ok(());
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = apps;
        Ok(())
    }
}

fn icon_cache_key(source: &str, is_shortcut: bool) -> u64 {
    let normalized = format!("{is_shortcut}:{}", source.to_lowercase());
    let modified = fs::metadata(source)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_nanos() as u64);
    normalized
        .bytes()
        .chain(modified.to_le_bytes())
        .fold(0xcbf29ce484222325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
}

#[cfg(target_os = "windows")]
fn extract_app_icons(jobs: &[IconJob]) -> Result<(), String> {
    const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$shell = New-Object -ComObject WScript.Shell
$utf8 = [System.Text.UTF8Encoding]::new($false)
$reader = [System.IO.StreamReader]::new([Console]::OpenStandardInput(), $utf8)
$jobs = ConvertFrom-Json -InputObject $reader.ReadToEnd()
$reader.Dispose()
foreach ($job in $jobs) {
  $temporaryPath = "$($job.output).tmp"
  try {
    if (Test-Path -LiteralPath $temporaryPath) {
      Remove-Item -LiteralPath $temporaryPath -Force
    }
    $iconPath = [Environment]::ExpandEnvironmentVariables([string]$job.source)
    if ($job.is_shortcut) {
      $shortcut = $shell.CreateShortcut($iconPath)
      $target = [Environment]::ExpandEnvironmentVariables([string]$shortcut.TargetPath)
      $shortcutIcon = [Environment]::ExpandEnvironmentVariables([string]$shortcut.IconLocation)
      $shortcutIcon = ($shortcutIcon -replace ',\s*-?\d+\s*$', '').Trim('"')
      $useTarget = [string]::IsNullOrWhiteSpace($shortcutIcon)
      if ($shortcutIcon -match '(?i)(^|\\)shell32\.dll$' -and (Test-Path -LiteralPath $target)) {
        $useTarget = $true
      }
      $candidates = @()
      if (-not $useTarget) { $candidates += $shortcutIcon }
      if (-not [string]::IsNullOrWhiteSpace($target)) { $candidates += $target }
    } else {
      $candidates = @($iconPath)
      if (-not (Test-Path -LiteralPath $iconPath)) {
        $resolved = Get-Command -Name $iconPath -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($null -ne $resolved) {
          $iconPath = $resolved.Source
          if ($iconPath -match '\\bin\\code\.cmd$') {
            $candidate = Join-Path (Split-Path (Split-Path $iconPath)) 'Code.exe'
            if (Test-Path -LiteralPath $candidate) { $iconPath = $candidate }
          }
          $candidates = @($iconPath)
        }
      }
    }
    $icon = $null
    foreach ($resolvedPath in $candidates) {
      if (-not [string]::IsNullOrWhiteSpace($resolvedPath) -and (Test-Path -LiteralPath $resolvedPath)) {
        $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($resolvedPath)
        if ($null -ne $icon) { break }
      }
    }
    if ($null -eq $icon) { continue }
    $bitmap = [System.Drawing.Bitmap]::new(48, 48)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.Clear([System.Drawing.Color]::Transparent)
    $graphics.DrawIcon($icon, [System.Drawing.Rectangle]::new(0, 0, 48, 48))
    $bitmap.Save($temporaryPath, [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose()
    $bitmap.Dispose()
    $icon.Dispose()
    if ((Get-Item -LiteralPath $temporaryPath).Length -gt 0) {
      Move-Item -LiteralPath $temporaryPath -Destination ([string]$job.output) -Force
    } else {
      Remove-Item -LiteralPath $temporaryPath -Force
    }
  } catch {
    if (Test-Path -LiteralPath $temporaryPath) {
      Remove-Item -LiteralPath $temporaryPath -Force
    }
  }
}
"#;

    let json = serde_json::to_vec(jobs).map_err(|error| error.to_string())?;
    let mut process = Command::new("powershell.exe");
    process
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            SCRIPT,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        process.creation_flags(0x08000000);
    }
    let mut child = process
        .spawn()
        .map_err(|error| format!("Could not start PowerShell: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&json)
            .map_err(|error| format!("Could not send icon jobs to PowerShell: {error}"))?;
    }
    let status = child
        .wait()
        .map_err(|error| format!("Could not read PowerShell result: {error}"))?;
    if !status.success() {
        return Err(format!("PowerShell exited with status {status}"));
    }
    Ok(())
}

#[tauri::command]
fn load_notes() -> Result<Vec<LauncherCommand>, String> {
    let path = data_path("notes.txt")?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let contents = fs::read_to_string(path).map_err(|error| error.to_string())?;
    Ok(contents
        .lines()
        .filter_map(|line| {
            let (timestamp, text) = line.split_once(" - ")?;
            Some(LauncherCommand {
                name: text.to_string(),
                kind: "note".to_string(),
                target: text.to_string(),
                description: format!("Saved {timestamp}"),
                args: vec![],
                discovered: false,
                icon: None,
            })
        })
        .rev()
        .take(100)
        .collect())
}

#[tauri::command]
fn save_note(text: String) -> Result<(), String> {
    let path = data_path("notes.txt")?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_secs();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| error.to_string())?;
    writeln!(file, "{timestamp} - {text}").map_err(|error| error.to_string())
}

#[tauri::command]
fn hide_window(window: tauri::WebviewWindow) -> Result<(), String> {
    window.hide().map_err(|error| error.to_string())
}

#[tauri::command]
fn set_window_height(window: tauri::WebviewWindow, height: u32) -> Result<(), String> {
    let height = height.clamp(88, 464);
    window
        .set_size(tauri::LogicalSize::new(740.0, f64::from(height)))
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn execute_command(command: LauncherCommand) -> Result<(), String> {
    let target = expand_environment(&command.target);
    match command.kind.as_str() {
        "app" | "exe" => {
            if command.discovered || target.to_lowercase().ends_with(".lnk") {
                #[cfg(target_os = "windows")]
                {
                    let mut process = Command::new("cmd");
                    process.arg("/C").arg("start").arg("").arg(&target);
                    return spawn_detached(&mut process);
                }
                #[cfg(not(target_os = "windows"))]
                return Err("Start Menu shortcuts can only be opened on Windows".to_string());
            }
            let mut process = Command::new(&target);
            process.args(&command.args);
            spawn_detached(&mut process)
        }
        "vscode" => {
            let mut process = Command::new("code");
            process.arg(&target);
            process.args(&command.args);
            spawn_detached(&mut process)
        }
        "url" | "folder" => open_with_system(&target),
        "shell" => run_shell(&target),
        "builtin" => run_builtin_command(&target),
        other => Err(format!("Unsupported command type: {other}")),
    }
}

#[cfg(target_os = "windows")]
fn run_builtin_command(command: &str) -> Result<(), String> {
    match command {
        "lock" => {
            let mut process = Command::new("rundll32.exe");
            process.arg("user32.dll,LockWorkStation");
            spawn_detached(&mut process)
        }
        "sleep" => {
            let mut process = Command::new("powershell.exe");
            process.args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.Application]::SetSuspendState([System.Windows.Forms.PowerState]::Suspend, $false, $false)",
            ]);
            spawn_detached(&mut process)
        }
        "trash" => {
            let mut process = Command::new("powershell.exe");
            process.args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "Clear-RecycleBin -Force -ErrorAction SilentlyContinue",
            ]);
            spawn_detached(&mut process)
        }
        other => Err(format!("Unsupported built-in command: {other}")),
    }
}

#[cfg(not(target_os = "windows"))]
fn run_builtin_command(_command: &str) -> Result<(), String> {
    Err("Built-in system commands are only available on Windows".to_string())
}

fn expand_environment(value: &str) -> String {
    let mut expanded = value.to_string();
    for (key, replacement) in std::env::vars() {
        expanded = expanded.replace(&format!("%{key}%"), &replacement);
    }
    expanded
}

fn spawn_detached(command: &mut Command) -> Result<(), String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn open_with_system(target: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", "", target]);
        return spawn_detached(&mut command);
    }
    #[cfg(target_os = "macos")]
    {
        let mut command = Command::new("open");
        command.arg(target);
        return spawn_detached(&mut command);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut command = Command::new("xdg-open");
        command.arg(target);
        return spawn_detached(&mut command);
    }
}

fn run_shell(target: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let mut command = Command::new("cmd");
        command.args(["/C", target]);
        return spawn_detached(&mut command);
    }
    #[cfg(target_os = "macos")]
    {
        let mut command = Command::new("sh");
        command.args(["-c", target]);
        return spawn_detached(&mut command);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut command = Command::new("sh");
        command.args(["-c", target]);
        return spawn_detached(&mut command);
    }
}

fn open_data_file(path: &Path) -> Result<(), String> {
    open_with_system(
        path.to_str()
            .ok_or_else(|| "Invalid file path".to_string())?,
    )
}

fn log_tray_error(action: &str, result: Result<(), String>) {
    if let Err(error) = result {
        eprintln!("QuickBar could not {action}: {error}");
    }
}

#[cfg(target_os = "windows")]
fn is_autostart_enabled() -> Result<bool, String> {
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NOT_FOUND: i32 = 0x80070002u32 as i32;

    match windows_registry::CURRENT_USER.open(RUN_KEY) {
        Ok(key) => match key.get_string("QuickBar") {
            Ok(_) => Ok(true),
            Err(error) if error.code().0 == VALUE_NOT_FOUND => Ok(false),
            Err(error) => Err(error.to_string()),
        },
        Err(error) if error.code().0 == VALUE_NOT_FOUND => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(not(target_os = "windows"))]
fn is_autostart_enabled() -> Result<bool, String> {
    Ok(false)
}

#[cfg(target_os = "windows")]
fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NOT_FOUND: i32 = 0x80070002u32 as i32;

    // Keep registration per-user even when QuickBar is launched elevated.
    if enabled {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let command = format!("\"{}\" --hidden", executable.display());
        windows_registry::CURRENT_USER
            .create(RUN_KEY)
            .and_then(|key| key.set_string("QuickBar", command))
            .map_err(|error| error.to_string())
    } else {
        match windows_registry::CURRENT_USER.open(RUN_KEY) {
            Ok(key) => match key.remove_value("QuickBar") {
                Ok(()) => Ok(()),
                Err(error) if error.code().0 == VALUE_NOT_FOUND => Ok(()),
                Err(error) => Err(error.to_string()),
            },
            Err(error) if error.code().0 == VALUE_NOT_FOUND => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn set_autostart_enabled(_enabled: bool) -> Result<(), String> {
    Err("Start with Windows is only available on Windows".to_string())
}

fn position_on_active_monitor(window: &tauri::WebviewWindow) -> Result<(), String> {
    let monitors = window
        .available_monitors()
        .map_err(|error| error.to_string())?;
    let monitor_under_cursor = cursor_position().and_then(|(x, y)| {
        monitors.iter().find(|monitor| {
            let position = monitor.position();
            let size = monitor.size();
            let right = i64::from(position.x) + i64::from(size.width);
            let bottom = i64::from(position.y) + i64::from(size.height);
            i64::from(x) >= i64::from(position.x)
                && i64::from(x) < right
                && i64::from(y) >= i64::from(position.y)
                && i64::from(y) < bottom
        })
    });
    let monitor = match monitor_under_cursor {
        Some(monitor) => monitor.clone(),
        None => match window
            .current_monitor()
            .map_err(|error| error.to_string())?
        {
            Some(monitor) => monitor,
            None => monitors
                .into_iter()
                .next()
                .ok_or_else(|| "No display monitor is available".to_string())?,
        },
    };
    let monitor_position = monitor.position();
    let monitor_size = monitor.size();
    let window_size = window.outer_size().map_err(|error| error.to_string())?;
    let x = monitor_position.x + (monitor_size.width as i32 - window_size.width as i32) / 2;
    let y = monitor_position.y + (monitor_size.height as i32 * 28 / 100);
    window
        .set_position(tauri::PhysicalPosition::new(x, y))
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "windows")]
fn cursor_position() -> Option<(i32, i32)> {
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};

    let mut point = POINT { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x, point.y))
}

#[cfg(not(target_os = "windows"))]
fn cursor_position() -> Option<(i32, i32)> {
    None
}

fn toggle_window(app: &AppHandle) {
    let result = (|| {
        let window = app
            .get_webview_window("main")
            .ok_or_else(|| "Main window is missing".to_string())?;
        if window.is_visible().map_err(|error| error.to_string())? {
            window.hide().map_err(|error| error.to_string())
        } else {
            position_on_active_monitor(&window)?;
            window.show().map_err(|error| error.to_string())?;
            window.set_focus().map_err(|error| error.to_string())?;
            app.emit("launcher-focus", ())
                .map_err(|error| error.to_string())
        }
    })();
    log_tray_error("toggle the launcher window", result);
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show_hide = MenuItem::with_id(app, "show-hide", "Show / Hide", true, None::<&str>)?;
    let commands = MenuItem::with_id(app, "commands", "Open commands.json", true, None::<&str>)?;
    let notes = MenuItem::with_id(app, "notes", "Open notes.txt", true, None::<&str>)?;
    let start_with_windows = CheckMenuItem::with_id(
        app,
        "start-with-windows",
        "Start with Windows",
        cfg!(all(target_os = "windows", not(debug_assertions))),
        is_autostart_enabled().map_err(std::io::Error::other)?,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[&show_hide, &commands, &notes, &start_with_windows, &quit],
    )?;
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png"))?;
    let startup_item = start_with_windows.clone();
    TrayIconBuilder::new()
        .icon(icon)
        .menu(&menu)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "show-hide" => toggle_window(app),
            "commands" => {
                let result = ensure_commands_file().and_then(|path| open_data_file(&path));
                log_tray_error("open commands.json", result);
            }
            "notes" => {
                let result = data_path("notes.txt").and_then(|path| {
                    if !path.exists() {
                        fs::File::create(&path).map_err(|error| error.to_string())?;
                    }
                    open_data_file(&path)
                });
                log_tray_error("open notes.txt", result);
            }
            "start-with-windows" => {
                let result = is_autostart_enabled().and_then(|enabled| {
                    set_autostart_enabled(!enabled)
                        .and_then(|_| is_autostart_enabled())
                        .and_then(|enabled| {
                            startup_item
                                .set_checked(enabled)
                                .map_err(|error| error.to_string())
                        })
                });
                if result.is_err() {
                    match is_autostart_enabled() {
                        Ok(enabled) => {
                            if let Err(error) = startup_item.set_checked(enabled) {
                                eprintln!("QuickBar could not update startup menu state: {error}");
                            }
                        }
                        Err(error) => {
                            eprintln!("QuickBar could not read startup state: {error}");
                        }
                    }
                }
                log_tray_error("update Windows startup", result);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

#[cfg(all(target_os = "windows", not(debug_assertions)))]
fn enable_autostart_on_first_release(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let config_dir = app.path().app_config_dir()?;
    let marker = config_dir.join("autostart-configured");
    if !marker.exists() {
        fs::create_dir_all(&config_dir)?;
        set_autostart_enabled(true).map_err(std::io::Error::other)?;
        fs::write(marker, b"enabled")?;
    }
    Ok(())
}

#[cfg(any(not(target_os = "windows"), debug_assertions))]
fn enable_autostart_on_first_release(_app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name("QuickBar")
                .args(["--hidden"])
                .build(),
        )
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        toggle_window(app);
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            load_commands,
            load_notes,
            execute_command,
            save_note,
            hide_window,
            set_window_height
        ])
        .setup(|app| {
            enable_autostart_on_first_release(app.handle())?;
            let window = app.get_webview_window("main").ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::NotFound, "Main window is missing")
            })?;
            position_on_active_monitor(&window).map_err(std::io::Error::other)?;

            ensure_commands_file().map_err(std::io::Error::other)?;
            setup_tray(app.handle())?;
            app.global_shortcut().register("Alt+Space")?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(false) = event {
                if let Err(error) = window.hide() {
                    eprintln!("QuickBar could not hide the unfocused window: {error}");
                }
            }
        });

    builder
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::builtin_commands;

    #[test]
    fn windows_system_actions_are_searchable_builtins() {
        let commands = builtin_commands();

        assert_eq!(commands.len(), 3);
        for target in ["lock", "sleep", "trash"] {
            let command = commands
                .iter()
                .find(|command| command.target == target)
                .expect("built-in action should be registered");
            assert_eq!(command.kind, "builtin");
            assert!(!command.name.is_empty());
        }
    }
}
