#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod local_tiles;
mod osgb;
mod rasters;
mod vectors;
mod wms;

#[tauri::command]
fn identify_source_path(path: String) -> Option<&'static str> {
    let path = std::path::Path::new(&path);
    if path.is_dir() {
        return if path.join("tileset.json").is_file() {
            Some("3dtiles")
        } else if path.join("layer.json").is_file() {
            Some("terrain")
        } else if osgb::is_project(path) {
            Some("osgb")
        } else {
            Some("directory")
        };
    }
    if !path.is_file() {
        return None;
    }
    if osgb::is_osgb(path) {
        return Some("osgb");
    }
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "tif" | "tiff" => Some("geotiff"),
        "shp" | "fgb" | "geojson" | "json" => Some("vector"),
        "glb" | "obj" | "fbx" => Some("model"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::identify_source_path;

    #[test]
    fn dropped_files_and_manifests_select_the_expected_source() {
        let temp = tempfile::tempdir().unwrap();
        let path = |name| temp.path().join(name).to_str().unwrap().to_owned();
        for (name, expected) in [
            ("photo.TIF", "geotiff"),
            ("road.fgb", "vector"),
            ("room.FBX", "model"),
            ("Data.OSGB", "osgb"),
        ] {
            std::fs::write(path(name), []).unwrap();
            assert_eq!(identify_source_path(path(name)), Some(expected));
        }
        assert_eq!(identify_source_path(path("missing.shp")), None);
        for (dir, manifest, expected) in [
            ("terrain", "layer.json", "terrain"),
            ("tiles", "tileset.json", "3dtiles"),
            ("osgb", "Data.osgb", "osgb"),
        ] {
            std::fs::create_dir(path(dir)).unwrap();
            std::fs::write(temp.path().join(dir).join(manifest), b"{}").unwrap();
            assert_eq!(identify_source_path(path(dir)), Some(expected));
        }
    }
}

#[tauri::command]
async fn choose_source_path(app: tauri::AppHandle, kind: String) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    tauri::async_runtime::spawn_blocking(move || {
        let picker = app.dialog().file();
        let filter: Option<(&str, &[&str])> = match kind.as_str() {
            "geotiff" => Some(("GeoTIFF", &["tif", "tiff"])),
            "vector" => Some(("矢量文件", &["shp", "fgb", "geojson", "json"])),
            "model" => Some(("三维模型", &["glb", "obj", "fbx"])),
            _ => None,
        };
        let selected = match filter {
            Some((name, extensions)) => picker
                .set_title("选择文件")
                .add_filter(name, extensions)
                .blocking_pick_file(),
            None if kind == "osgb" => picker
                .set_title("选择 OSGB 工程目录")
                .blocking_pick_folder(),
            None => picker.set_title("选择瓦片目录").blocking_pick_folder(),
        };
        selected
            .map(|entry| {
                let path = entry.into_path().map_err(|error| error.to_string())?;
                path.into_os_string()
                    .into_string()
                    .map_err(|_| "无法读取该路径中的字符。".to_owned())
            })
            .transpose()
    })
    .await
    .map_err(|error| error.to_string())?
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(local_tiles::Directories::default())
        .manage(rasters::Rasters::default())
        .manage(vectors::Vectors::default())
        .manage(wms::Services::default())
        .invoke_handler(tauri::generate_handler![
            local_tiles::mount_directory,
            local_tiles::mount_model,
            local_tiles::unmount_directory,
            rasters::mount_raster,
            rasters::unmount_raster,
            vectors::mount_vector,
            vectors::unmount_vector,
            choose_source_path,
            identify_source_path,
            osgb::open_osgb,
            wms::discover_wms,
            wms::mount_wms,
            wms::unmount_wms
        ])
        .register_asynchronous_uri_scheme_protocol("gisdata", |context, request, responder| {
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(local_tiles::serve(&app, request.uri().path()));
            });
        })
        .run(tauri::generate_context!())
        .expect("failed to launch GIS data preview");
}
