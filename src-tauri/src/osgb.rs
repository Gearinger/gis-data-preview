use std::path::{Path, PathBuf};

#[cfg(windows)]
const VIEWER_ARGS: &[&str] = &[
    "--window",
    "64",
    "64",
    "1100",
    "720",
    "--SingleThreaded",
    "--run-max-frame-rate",
    "60",
];

pub fn is_osgb(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("osgb"))
}

pub fn is_project(path: &Path) -> bool {
    path.join("Data.osgb").is_file()
        || path.join("tileset.osgb").is_file()
        || (path.join("Data").is_dir() && path.join("metadata.xml").is_file())
}

fn entries(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut entries = std::fs::read_dir(path)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort();
    Ok(entries)
}

fn roots(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    if path.is_file() {
        return Ok(is_osgb(path)
            .then(|| path.to_path_buf())
            .into_iter()
            .collect());
    }
    for name in ["Data.osgb", "tileset.osgb"] {
        let entry = path.join(name);
        if entry.is_file() {
            return Ok(vec![entry]);
        }
    }
    let data = path.join("Data");
    let directory = if data.is_dir() { data.as_path() } else { path };
    let mut roots = Vec::new();
    let mut direct = Vec::new();
    for entry in entries(directory)? {
        if entry.is_dir() {
            let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let root = entry.join(format!("{name}.osgb"));
            if root.is_file() {
                roots.push(root);
            }
        } else if entry.is_file() && is_osgb(&entry) {
            direct.push(entry);
        }
    }
    if roots.is_empty() && direct.len() == 1 {
        return Ok(direct);
    }
    Ok(roots)
}

#[tauri::command]
pub async fn open_osgb(
    app: tauri::AppHandle,
    path: String,
    unlit: Option<bool>,
) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = (app, path, unlit);
        Err("OSGB 原生预览当前支持 Windows。".into())
    }
    #[cfg(windows)]
    tauri::async_runtime::spawn_blocking(move || {
        launch(&app, Path::new(&path), unlit.unwrap_or(false))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(windows)]
fn launch(app: &tauri::AppHandle, path: &Path, unlit: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use tauri::Manager;

    let path = std::path::absolute(path).map_err(|error| format!("无法访问 OSGB 路径：{error}"))?;
    let roots = roots(&path).map_err(|error| format!("无法读取 OSGB 目录：{error}"))?;
    if roots.is_empty() {
        return Err(
            "找不到 OSGB 工程入口。请选择包含入口的工程目录，或直接拖入入口 .osgb 文件。".into(),
        );
    }
    use std::os::windows::ffi::OsStrExt;
    if !unlit
        && roots
            .iter()
            .map(|root| root.as_os_str().encode_wide().count() + 3)
            .sum::<usize>()
            > 30_000
    {
        return Err("工程包含过多独立根瓦片，请选择工程的总入口 .osgb 或分区预览。".into());
    }

    let runtime = std::env::var_os("GIS_PREVIEW_OSG_BIN")
        .map(PathBuf::from)
        .map(Ok)
        .unwrap_or_else(|| app.path().resource_dir().map(|dir| dir.join("osg")))
        .map_err(|error| error.to_string())?;
    let executable = runtime.join("osgviewer.exe");
    if !executable.is_file() {
        return Err(
            "找不到 OpenSceneGraph 预览程序，请使用包含 OSGB 支持的 Windows 安装包。".into(),
        );
    }
    let output =
        tempfile::tempfile().map_err(|error| format!("无法创建 OSGB 诊断日志：{error}"))?;
    let stdout = output.try_clone().map_err(|error| error.to_string())?;
    let stderr = output.try_clone().map_err(|error| error.to_string())?;
    let preview_scene = unlit
        .then(|| unlit_scene(&roots))
        .transpose()
        .map_err(|error| format!("无法创建无光照预览：{error}"))?;
    let inputs = match &preview_scene {
        Some(scene) => vec![scene.to_path_buf()],
        None => roots,
    };
    let mut child = Command::new(executable)
        .args(VIEWER_ARGS)
        .args(inputs)
        .current_dir(&runtime)
        .env("OSG_LIBRARY_PATH", &runtime)
        .env_remove("OSG_FILE_PATH")
        .creation_flags(0x08000000) // CREATE_NO_WINDOW hides only the console.
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .map_err(|error| format!("无法启动 OpenSceneGraph：{error}"))?;
    let app = app.clone();
    std::thread::spawn(move || {
        let status = child.wait();
        drop(preview_scene);
        report_exit(&app, &path, status, output);
    });
    Ok(())
}

#[cfg(windows)]
fn unlit_scene(roots: &[PathBuf]) -> std::io::Result<tempfile::TempPath> {
    use std::io::Write;

    // The temporary scene references the original data and overrides only lighting.
    let mut scene = tempfile::Builder::new()
        .prefix("gis-preview-")
        .suffix(".osgt")
        .tempfile()?;
    writeln!(
        scene,
        "#Ascii Scene\n#Version 161\n#Generator OpenSceneGraph 3.6.5"
    )?;
    writeln!(scene, "osg::ProxyNode {{\n  UniqueID 1\n  StateSet TRUE {{\n    osg::StateSet {{\n      UniqueID 2\n      ModeList 1 {{\n        GL_LIGHTING OVERRIDE\n      }}\n    }}\n  }}")?;
    writeln!(scene, "  FileNames {} {{", roots.len())?;
    for root in roots {
        writeln!(
            scene,
            "    \"{}\"",
            root.to_string_lossy().replace('\\', "/")
        )?;
    }
    writeln!(scene, "  }}\n}}")?;
    scene.flush()?;
    Ok(scene.into_temp_path())
}

#[cfg(windows)]
fn report_exit(
    app: &tauri::AppHandle,
    path: &Path,
    status: std::io::Result<std::process::ExitStatus>,
    mut output: std::fs::File,
) {
    use std::io::{Read, Seek, SeekFrom};
    use tauri::{Emitter, Manager};

    let status_text = match &status {
        Ok(status) => status.to_string(),
        Err(error) => error.to_string(),
    };
    let log_path = app.path().app_log_dir().ok().and_then(|directory| {
        let length = output.metadata().ok()?.len();
        output
            .seek(SeekFrom::Start(length.saturating_sub(32 * 1024)))
            .ok()?;
        let mut bytes = Vec::new();
        output.take(32 * 1024).read_to_end(&mut bytes).ok()?;
        std::fs::create_dir_all(&directory).ok()?;
        let log_path = directory.join("osgb-preview.log");
        let log = format!(
            "Source: {}\nExit: {status_text}\n{}",
            path.display(),
            String::from_utf8_lossy(&bytes)
        );
        std::fs::write(&log_path, log).ok()?;
        Some(log_path)
    });
    if !status.is_ok_and(|status| status.success()) {
        let mut message = format!("OSGB 预览窗口异常退出（{status_text}）。");
        if let Some(log_path) = log_path {
            message.push_str(&format!("诊断日志：{}", log_path.display()));
        }
        let _ = app.emit("osgb-preview-error", message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn unlit_preview_references_original_paths_and_cleans_up() {
        let root = PathBuf::from(r"C:\test data\Tile_0.osgb");
        let scene = unlit_scene(&[root]).unwrap();
        let path = scene.to_path_buf();
        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(contents.contains("GL_LIGHTING OVERRIDE"));
        assert!(contents.contains("\"C:/test data/Tile_0.osgb\""));
        drop(scene);
        assert!(!path.exists());
    }

    #[test]
    fn resolves_project_roots_without_opening_child_lods() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path();
        let tile = path.join("Data/Tile_0");
        std::fs::create_dir_all(&tile).unwrap();
        let root = tile.join("Tile_0.osgb");
        std::fs::write(&root, []).unwrap();
        std::fs::write(tile.join("Tile_0_L18.osgb"), []).unwrap();
        assert_eq!(roots(path).unwrap(), vec![root.clone()]);
        assert_eq!(roots(&root).unwrap(), vec![root]);
        let entry = path.join("Data.osgb");
        std::fs::write(&entry, []).unwrap();
        assert_eq!(roots(path).unwrap(), vec![entry]);
    }
}
