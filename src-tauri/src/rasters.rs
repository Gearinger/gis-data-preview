use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

const HALF_WORLD: f64 = 20_037_508.342_789_244;

#[derive(Default)]
pub struct Rasters(Mutex<HashMap<String, Arc<Raster>>>);

struct Raster {
    path: PathBuf,
    runtime: GdalRuntime,
    source_crs: Option<String>,
    bands: Vec<String>,
    use_last_band_as_alpha: bool,
    render: Mutex<()>,
    active: AtomicBool,
}

#[derive(Default)]
pub(crate) struct GdalRuntime {
    bundle: Option<PathBuf>,
}

impl GdalRuntime {
    pub(crate) fn for_app(app: &tauri::AppHandle) -> Self {
        use tauri::Manager;
        let bundle = app
            .path()
            .resource_dir()
            .ok()
            .map(|dir| dir.join("gdal"))
            .filter(|dir| dir.join(executable("gdalinfo")).is_file());
        Self { bundle }
    }
}

fn executable(program: &str) -> String {
    format!("{program}{}", std::env::consts::EXE_SUFFIX)
}

#[tauri::command]
pub async fn mount_raster(
    id: String,
    path: String,
    source_crs: Option<String>,
    use_last_band_as_alpha: bool,
    app: tauri::AppHandle,
) -> Result<[f64; 4], String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        if !matches!(
            source_crs.as_deref(),
            None | Some("EPSG:4326" | "EPSG:3857")
        ) {
            return Err("源坐标系无效。".into());
        }
        let path = PathBuf::from(path);
        if !path.is_absolute()
            || !path.is_file()
            || !path
                .extension()
                .and_then(|v| v.to_str())
                .is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "tif" | "tiff"))
        {
            return Err("请输入本地 GeoTIFF 文件的绝对路径。".into());
        }
        let runtime = GdalRuntime::for_app(&app);
        let workspace = tempfile::tempdir().map_err(|err| err.to_string())?;
        let vrt = workspace.path().join("extent.vrt");
        let mut warp = gdal(&runtime, "gdalwarp");
        warp.args(["-q", "-if", "GTiff", "-of", "VRT", "-t_srs", "EPSG:4326"]);
        let source = run(gdal(&runtime, "gdalinfo")
            .args(["-if", "GTiff", "-json", "-nomd"])
            .arg(&path))?;
        let source: Value =
            serde_json::from_slice(&source.stdout).map_err(|err| err.to_string())?;
        let bands = preview_bands(&source)?;
        if use_last_band_as_alpha {
            let last = source["bands"].as_array().map_or(0, Vec::len).to_string();
            if bands.contains(&last) {
                return Err("末波段是显示波段，无法同时用作透明度。".into());
            }
        }
        if let Some(crs) = &source_crs {
            warp.args(["-s_srs", crs]);
        } else if source["coordinateSystem"]["wkt"].as_str().is_none() {
            return Err("文件缺少坐标系。请选择源坐标系后重试。".into());
        }
        run(warp.arg(&path).arg(&vrt))?;
        let info = run(gdal(&runtime, "gdalinfo")
            .args(["-json", "-nomd"])
            .arg(&vrt))?;
        let json: Value = serde_json::from_slice(&info.stdout).map_err(|err| err.to_string())?;
        let lower = &json["cornerCoordinates"]["lowerLeft"];
        let upper = &json["cornerCoordinates"]["upperRight"];
        let bounds = match (
            lower[0].as_f64(),
            lower[1].as_f64(),
            upper[0].as_f64(),
            upper[1].as_f64(),
        ) {
            (Some(w), Some(s), Some(e), Some(n)) if w < e && s < n => [
                w.max(-180.0),
                s.max(-85.05112878),
                e.min(180.0),
                n.min(85.05112878),
            ],
            _ => return Err("无法确定 GeoTIFF 的地理范围。".into()),
        };
        if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
            return Err("影像不在 Web 墨卡托显示范围内。".into());
        }
        let raster = Raster {
            path,
            runtime,
            render: Mutex::new(()),
            source_crs,
            bands,
            use_last_band_as_alpha,
            active: AtomicBool::new(true),
        };
        app.state::<Rasters>()
            .0
            .lock()
            .map_err(|err| err.to_string())?
            .insert(id, Arc::new(raster));
        Ok(bounds)
    })
    .await
    .map_err(|err| err.to_string())?
}

fn preview_bands(source: &Value) -> Result<Vec<String>, String> {
    let bands = source["bands"]
        .as_array()
        .filter(|bands| !bands.is_empty())
        .ok_or("GeoTIFF 没有可显示的波段。")?;
    let rgb = ["Red", "Green", "Blue"].map(|color| {
        bands
            .iter()
            .find(|band| band["colorInterpretation"].as_str() == Some(color))
            .and_then(|band| band["band"].as_u64())
    });
    match rgb {
        [Some(red), Some(green), Some(blue)] => {
            Ok(vec![red.to_string(), green.to_string(), blue.to_string()])
        }
        _ => Ok(vec!["1".into()]),
    }
}

#[tauri::command]
pub fn unmount_raster(id: String, rasters: tauri::State<Rasters>) -> Result<(), String> {
    if let Some(raster) = rasters.0.lock().map_err(|err| err.to_string())?.remove(&id) {
        raster.active.store(false, Ordering::Relaxed);
    }
    Ok(())
}

pub fn tile(rasters: &Rasters, id: &str, fragment: &str) -> Option<Result<Vec<u8>, String>> {
    let raster = rasters.0.lock().ok()?.get(id)?.clone();
    Some(render_tile(&raster, fragment))
}

pub fn tile_extent(fragment: &str) -> Result<[String; 4], String> {
    let coords = fragment
        .strip_suffix(".png")
        .ok_or("瓦片路径无效")?
        .split('/')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "瓦片编号无效")?;
    let [z, x, y] = coords.as_slice() else {
        return Err("瓦片路径无效".into());
    };
    let matrix = 1_u32
        .checked_shl(*z)
        .filter(|_| *z <= 24)
        .ok_or("缩放级别无效")?;
    if *x >= matrix || *y >= matrix {
        return Err("瓦片编号越界".into());
    }
    let size = HALF_WORLD * 2.0 / f64::from(matrix);
    let west = -HALF_WORLD + f64::from(*x) * size;
    let north = HALF_WORLD - f64::from(*y) * size;
    Ok([west, north - size, west + size, north].map(|v| v.to_string()))
}

fn render_tile(raster: &Raster, fragment: &str) -> Result<Vec<u8>, String> {
    let extent = tile_extent(fragment)?;
    let _guard = raster.render.lock().map_err(|err| err.to_string())?;
    if !raster.active.load(Ordering::Relaxed) {
        return Err("GeoTIFF 图层已移除。".into());
    }
    let workspace = tempfile::tempdir().map_err(|err| err.to_string())?;
    let vrt = workspace.path().join("tile.vrt");
    let mut warp = gdal(&raster.runtime, "gdalwarp");
    warp.args(["-if", "GTiff"]);
    for band in &raster.bands {
        warp.args(["-srcband", band]);
    }
    if raster.use_last_band_as_alpha {
        warp.arg("-srcalpha");
    }
    warp.args([
        "-q",
        "-of",
        "VRT",
        "-t_srs",
        "EPSG:3857",
        "-r",
        "bilinear",
        "-dstalpha",
        "-te",
    ])
    .args(extent)
    .args(["-ts", "256", "256"]);
    if let Some(crs) = &raster.source_crs {
        warp.args(["-s_srs", crs]);
    }
    run(warp.arg(&raster.path).arg(&vrt))?;
    let png = workspace.path().join("tile.png");
    run(gdal(&raster.runtime, "gdal_translate")
        .args(["-q", "-of", "PNG", "-ot", "Byte"])
        .arg(vrt)
        .arg(&png))?;
    std::fs::read(png).map_err(|err| err.to_string())
}

pub(crate) fn gdal(runtime: &GdalRuntime, program: &str) -> Command {
    let mut command = if let Some(root) = &runtime.bundle {
        let mut command = Command::new(root.join(executable(program)));
        command.env("GDAL_DATA", root.join("gdal-data"));
        command.env("PROJ_DATA", root.join("proj-data"));
        #[cfg(target_os = "linux")]
        command.env("LD_LIBRARY_PATH", root.join("lib"));
        command
    } else if let Some(root) = std::env::var_os("GIS_PREVIEW_GDAL_BIN") {
        Command::new(PathBuf::from(root).join(executable(program)))
    } else {
        Command::new(program)
    };
    command.env("PROJ_NETWORK", "OFF");
    if let Some(path) = std::env::var_os("PROJ_DATA").filter(|_| runtime.bundle.is_none()) {
        let share = Path::new(&path).join("share");
        if !Path::new(&path).join("proj.db").is_file() && share.join("proj.db").is_file() {
            command.env("PROJ_DATA", share);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

pub(crate) fn run(command: &mut Command) -> Result<Output, String> {
    let output = command
        .output()
        .map_err(|err| format!("无法运行 {:?}：{err}", command.get_program()))?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}
