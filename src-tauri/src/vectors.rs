use crate::rasters::{gdal, run, GdalRuntime};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
};
use tauri::Manager;

#[derive(Default)]
pub struct Vectors(Mutex<HashMap<String, Arc<tempfile::TempDir>>>);

#[tauri::command]
pub async fn mount_vector(
    id: String,
    path: String,
    source_crs: Option<String>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = Path::new(&path);
        if !path.is_absolute() || !path.is_file() {
            return Err("请选择本地矢量文件。".into());
        }
        let temp = tempfile::tempdir().map_err(|err| err.to_string())?;
        convert_preview(
            &GdalRuntime::for_app(&app),
            path,
            &temp.path().join("preview.geojson"),
            source_crs.as_deref(),
        )?;
        app.state::<Vectors>()
            .0
            .lock()
            .map_err(|err| err.to_string())?
            .insert(id, Arc::new(temp));
        Ok(())
    })
    .await
    .map_err(|err| err.to_string())?
}

fn driver(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "shp" => Some("ESRI Shapefile"),
        "fgb" => Some("FlatGeobuf"),
        "geojson" | "json" => Some("GeoJSON"),
        _ => None,
    }
}

fn convert_preview(
    runtime: &GdalRuntime,
    source: &Path,
    output: &Path,
    source_crs: Option<&str>,
) -> Result<(), String> {
    let driver = driver(source).ok_or("请选择 SHP、FGB 或 GeoJSON 文件。")?;
    let mut convert = gdal(runtime, "ogr2ogr");
    convert.args([
        "-if",
        driver,
        "-f",
        "GeoJSON",
        "-t_srs",
        "EPSG:4326",
        "-lco",
        "RFC7946=YES",
    ]);
    if let Some(crs) = source_crs {
        if !matches!(crs, "EPSG:4326" | "EPSG:3857") {
            return Err("源坐标系无效。".into());
        }
        convert.args(["-s_srs", crs]);
    }
    run(convert.arg(output).arg(source))?;
    Ok(())
}

#[tauri::command]
pub fn unmount_vector(id: String, vectors: tauri::State<Vectors>) -> Result<(), String> {
    vectors.0.lock().map_err(|err| err.to_string())?.remove(&id);
    Ok(())
}

pub fn read(vectors: &Vectors, id: &str, fragment: &str) -> Option<Result<Vec<u8>, String>> {
    if fragment != "preview.geojson" {
        return None;
    }
    let temp = vectors.0.lock().ok()?.get(id)?.clone();
    Some(std::fs::read(temp.path().join(fragment)).map_err(|err| err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn recognizes_vector_drivers_case_insensitively() {
        assert_eq!(driver(Path::new("roads.SHP")), Some("ESRI Shapefile"));
        assert_eq!(driver(Path::new("roads.FGB")), Some("FlatGeobuf"));
        assert_eq!(driver(Path::new("roads.geojson")), Some("GeoJSON"));
        assert_eq!(driver(Path::new("roads.tif")), None);
    }

    #[test]
    #[ignore = "requires GDAL CLI tools"]
    fn renders_each_vector_format_in_wgs84() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = GdalRuntime::default();
        let original = temp.path().join("input.geojson");
        std::fs::write(&original, br#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"name":"sample"},"geometry":{"type":"Point","coordinates":[120,30]}}]}"#).unwrap();
        for (extension, format) in [
            ("geojson", "GeoJSON"),
            ("shp", "ESRI Shapefile"),
            ("fgb", "FlatGeobuf"),
        ] {
            let projected = temp.path().join(format!("projected.{extension}"));
            run(gdal(&runtime, "ogr2ogr")
                .args(["-f", format, "-t_srs", "EPSG:3857"])
                .arg(&projected)
                .arg(&original))
            .unwrap();
            let preview = temp.path().join(format!("preview-{extension}.geojson"));
            convert_preview(&runtime, &projected, &preview, None).unwrap();
            let data: Value = serde_json::from_slice(&std::fs::read(preview).unwrap()).unwrap();
            assert_eq!(
                data["features"][0]["geometry"]["coordinates"],
                json!([120.0, 30.0])
            );
            assert_eq!(data["features"][0]["properties"]["name"], "sample");
        }
    }
}
