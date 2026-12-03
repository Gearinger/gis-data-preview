use flate2::read::MultiGzDecoder;
use percent_encoding::percent_decode_str;
use std::{
    collections::HashMap,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Mutex,
};
use tauri::{
    http::{Response, StatusCode},
    Manager,
};

#[derive(Default)]
pub struct Directories(Mutex<HashMap<String, PathBuf>>);

#[tauri::command]
pub fn mount_directory(
    id: String,
    path: String,
    roots: tauri::State<Directories>,
) -> Result<(), String> {
    if !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') || id.is_empty() {
        return Err("数据源编号无效。".into());
    }
    if !Path::new(&path).is_absolute() {
        return Err("请输入本地目录的绝对路径。".into());
    }
    let root = std::fs::canonicalize(&path).map_err(|error| error.to_string())?;
    if !root.is_dir() {
        return Err("请选择瓦片所在的目录。".into());
    }
    roots
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .insert(id, root);
    Ok(())
}

#[tauri::command]
pub fn mount_model(
    id: String,
    path: String,
    roots: tauri::State<Directories>,
) -> Result<String, String> {
    let path = Path::new(&path);
    if !path.is_absolute()
        || !path.is_file()
        || !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "glb" | "obj" | "fbx"))
    {
        return Err("请选择本地 GLB、OBJ 或 FBX 文件。".into());
    }
    let parent = path
        .parent()
        .and_then(Path::to_str)
        .ok_or("模型目录无效。")?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("模型文件名无效。")?;
    mount_directory(id, parent.to_owned(), roots)?;
    Ok(name.into())
}

#[tauri::command]
pub fn unmount_directory(id: String, roots: tauri::State<Directories>) -> Result<(), String> {
    roots
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .remove(&id);
    Ok(())
}

pub fn serve(app: &tauri::AppHandle, path: &str) -> Response<Vec<u8>> {
    let raster = path
        .trim_start_matches('/')
        .split_once('/')
        .and_then(|(id, fragment)| {
            crate::vectors::read(&app.state::<crate::vectors::Vectors>(), id, fragment)
                .map(|result| (result, "application/geo+json"))
                .or_else(|| {
                    crate::rasters::tile(&app.state::<crate::rasters::Rasters>(), id, fragment)
                        .or_else(|| {
                            crate::wms::tile(&app.state::<crate::wms::Services>(), id, fragment)
                        })
                        .map(|result| (result, "image/png"))
                })
        });
    let result = match raster {
        Some((Ok(bytes), mime)) => Ok((bytes, mime)),
        Some((Err(error), _)) => {
            eprintln!("Tile: {error}");
            Err(StatusCode::UNPROCESSABLE_ENTITY)
        }
        None => read_asset(&app.state::<Directories>(), path),
    };
    let response = Response::builder().header("Access-Control-Allow-Origin", "*");
    match result {
        Ok((body, mime)) => response
            .header("Content-Type", mime)
            .body(body)
            .expect("valid tile response"),
        Err(status) => response
            .status(status)
            .body(Vec::new())
            .expect("valid error response"),
    }
}

fn read_asset(roots: &Directories, path: &str) -> Result<(Vec<u8>, &'static str), StatusCode> {
    let (id, encoded) = path
        .trim_start_matches('/')
        .split_once('/')
        .ok_or(StatusCode::NOT_FOUND)?;
    let decoded = percent_decode_str(encoded)
        .decode_utf8()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let requested = Path::new(decoded.as_ref());
    if !requested
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let root = roots
        .0
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .get(id)
        .cloned()
        .ok_or(StatusCode::NOT_FOUND)?;
    let file = root
        .join(requested)
        .canonicalize()
        .map_err(|_| StatusCode::NOT_FOUND)?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    let mime = match file
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "json" | "gltf" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "mvt" | "pbf" => "application/vnd.mapbox-vector-tile",
        _ => "application/octet-stream",
    };
    let mut bytes = std::fs::read(file).map_err(|_| StatusCode::NOT_FOUND)?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoded = Vec::new();
        MultiGzDecoder::new(bytes.as_slice())
            .read_to_end(&mut decoded)
            .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
        bytes = decoded;
    }
    Ok((bytes, mime))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_limit_asset_reads_to_the_registered_directory() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"));
        let roots = Directories::default();
        roots
            .0
            .lock()
            .unwrap()
            .insert("demo".into(), fixtures.join("src").canonicalize().unwrap());

        assert!(read_asset(&roots, "/demo/main.rs").is_ok());
        assert_eq!(
            read_asset(&roots, "/demo/%2e%2e/Cargo.toml").unwrap_err(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            read_asset(&roots, "/unknown/main.rs").unwrap_err(),
            StatusCode::NOT_FOUND
        );
    }
}
