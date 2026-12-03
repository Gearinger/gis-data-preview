use reqwest::{blocking::Client, Url};
use roxmltree::{Document, Node};
use serde::Serialize;
use std::{
    collections::HashMap,
    io::Read,
    sync::{LazyLock, Mutex},
    time::Duration,
};

static HTTP: LazyLock<Result<Client, reqwest::Error>> = LazyLock::new(|| {
    Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::none())
        .build()
});

#[derive(Default)]
pub struct Services(Mutex<HashMap<String, Service>>);

#[derive(Clone)]
struct Service {
    endpoint: Url,
    version: String,
    layer: String,
}

#[derive(Serialize)]
pub struct Capabilities {
    version: String,
    layers: Vec<Layer>,
}

#[derive(Serialize)]
struct Layer {
    name: String,
    title: String,
    bounds: Option<[f64; 4]>,
}

fn endpoint(address: &str) -> Result<Url, String> {
    let mut url = Url::parse(address).map_err(|_| "WMS 地址无效。")?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return Err("请输入 HTTP 或 HTTPS 的 WMS 服务地址。".into());
    }
    url.set_fragment(None);
    Ok(url)
}

fn request_url(endpoint: &Url, operation: &[(&str, &str)]) -> Url {
    const PARAMETERS: &[&str] = &[
        "service",
        "request",
        "version",
        "layers",
        "styles",
        "width",
        "height",
        "bbox",
        "format",
        "transparent",
        "crs",
        "srs",
        "exceptions",
    ];
    let mut url = endpoint.clone();
    let retained: Vec<_> = endpoint
        .query_pairs()
        .filter(|(key, _)| !PARAMETERS.iter().any(|name| key.eq_ignore_ascii_case(name)))
        .collect();
    url.query_pairs_mut()
        .clear()
        .extend_pairs(retained)
        .extend_pairs(operation);
    url
}

fn get(url: Url, limit: usize) -> Result<Vec<u8>, String> {
    let client = HTTP.as_ref().map_err(|error| error.to_string())?;
    let response = client
        .get(url)
        .send()
        .map_err(|error| error.without_url().to_string())?;
    if !response.status().is_success() {
        return Err(format!("WMS 返回 HTTP {}。", response.status().as_u16()));
    }
    let mut bytes = Vec::new();
    response
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取 WMS 响应失败。")?;
    if bytes.len() > limit {
        return Err("WMS 响应超过大小限制。".into());
    }
    Ok(bytes)
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.has_tag_name(name))
}

fn text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(node, name)?
        .text()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn bounds(node: Node<'_, '_>) -> Option<[f64; 4]> {
    let result: [f64; 4] = if let Some(bounds) = child(node, "EX_GeographicBoundingBox") {
        [
            "westBoundLongitude",
            "southBoundLatitude",
            "eastBoundLongitude",
            "northBoundLatitude",
        ]
        .iter()
        .map(|name| text(bounds, name)?.parse().ok())
        .collect::<Option<Vec<f64>>>()?
        .try_into()
        .ok()?
    } else {
        let bounds = child(node, "LatLonBoundingBox")?;
        ["minx", "miny", "maxx", "maxy"]
            .iter()
            .map(|name| bounds.attribute(*name)?.parse().ok())
            .collect::<Option<Vec<f64>>>()?
            .try_into()
            .ok()?
    };
    (result.iter().all(|value| value.is_finite()) && result[0] < result[2] && result[1] < result[3])
        .then_some(result)
}

fn parse(xml: &str) -> Result<Capabilities, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: 200_000,
    };
    let doc = Document::parse_with_options(xml, options)
        .map_err(|_| "无法解析 WMS GetCapabilities XML。")?;
    let root = doc.root_element();
    if !matches!(
        root.tag_name().name(),
        "WMS_Capabilities" | "WMT_MS_Capabilities"
    ) {
        return Err("服务未返回 WMS GetCapabilities 文档。".into());
    }
    let version = root.attribute("version").unwrap_or_default();
    if !matches!(version, "1.1.1" | "1.3.0") {
        return Err(format!("目前支持 WMS 1.1.1 和 1.3.0，服务返回 {version}。"));
    }
    let capability = child(root, "Capability").ok_or("WMS 文档缺少 Capability。")?;
    let png = child(capability, "Request")
        .and_then(|n| child(n, "GetMap"))
        .is_some_and(|get_map| {
            get_map.children().any(|n| {
                n.has_tag_name("Format")
                    && n.text()
                        .is_some_and(|v| v.trim().eq_ignore_ascii_case("image/png"))
            })
        });
    if !png {
        return Err("此 WMS 服务未声明支持 PNG GetMap。".into());
    }
    let mut layers = Vec::new();
    for node in capability.descendants().filter(|n| n.has_tag_name("Layer")) {
        let Some(name) = text(node, "Name") else {
            continue;
        };
        let parents = node.ancestors().filter(|n| n.has_tag_name("Layer"));
        let supported = parents.clone().any(|parent| {
            parent.children().any(|n| {
                (n.has_tag_name("CRS") || n.has_tag_name("SRS"))
                    && n.text().is_some_and(|v| {
                        v.split_whitespace()
                            .any(|part| part.eq_ignore_ascii_case("EPSG:3857"))
                    })
            })
        });
        if supported {
            layers.push(Layer {
                name: name.into(),
                title: text(node, "Title").unwrap_or(name).into(),
                bounds: parents.filter_map(bounds).next(),
            });
        }
    }
    if layers.is_empty() {
        return Err("此 WMS 服务没有支持 EPSG:3857 的可选图层。".into());
    }
    Ok(Capabilities {
        version: version.into(),
        layers,
    })
}

#[tauri::command]
pub async fn discover_wms(address: String) -> Result<Capabilities, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let endpoint = endpoint(&address)?;
        let url = request_url(
            &endpoint,
            &[("SERVICE", "WMS"), ("REQUEST", "GetCapabilities")],
        );
        let bytes = get(url, 16 * 1024 * 1024)?;
        parse(std::str::from_utf8(&bytes).map_err(|_| "WMS 文档编码须为 UTF-8。")?)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn mount_wms(
    id: String,
    address: String,
    version: String,
    layer: String,
    services: tauri::State<Services>,
) -> Result<(), String> {
    if !matches!(version.as_str(), "1.1.1" | "1.3.0") || layer.trim().is_empty() {
        return Err("请先读取服务并选择图层。".into());
    }
    let service = Service {
        endpoint: endpoint(&address)?,
        version,
        layer,
    };
    services
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .insert(id, service);
    Ok(())
}

#[tauri::command]
pub fn unmount_wms(id: String, services: tauri::State<Services>) -> Result<(), String> {
    services
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .remove(&id);
    Ok(())
}

pub fn tile(services: &Services, id: &str, fragment: &str) -> Option<Result<Vec<u8>, String>> {
    let service = services.0.lock().ok()?.get(id)?.clone();
    Some((|| {
        let bbox = crate::rasters::tile_extent(fragment)?.join(",");
        let crs_key = if service.version == "1.3.0" {
            "CRS"
        } else {
            "SRS"
        };
        let url = request_url(
            &service.endpoint,
            &[
                ("SERVICE", "WMS"),
                ("REQUEST", "GetMap"),
                ("VERSION", &service.version),
                ("LAYERS", &service.layer),
                ("STYLES", ""),
                (crs_key, "EPSG:3857"),
                ("BBOX", &bbox),
                ("WIDTH", "256"),
                ("HEIGHT", "256"),
                ("FORMAT", "image/png"),
                ("TRANSPARENT", "TRUE"),
            ],
        );
        let bytes = get(url, 8 * 1024 * 1024)?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("WMS GetMap 未返回 PNG 图像。".into());
        }
        Ok(bytes)
    })())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPABILITIES: &str = r#"<WMS_Capabilities xmlns="http://www.opengis.net/wms" version="1.3.0">
        <Capability><Request><GetMap><Format>image/png</Format></GetMap></Request>
        <Layer><CRS>EPSG:3857</CRS><Layer><Name>roads</Name><Title>Roads</Title></Layer></Layer>
        </Capability></WMS_Capabilities>"#;

    #[test]
    fn parses_inherited_projection_and_preserves_token() {
        assert_eq!(parse(CAPABILITIES).unwrap().layers[0].name, "roads");
        let url = endpoint("https://example.invalid/wms?token=a%2Bb&Request=GetMap").unwrap();
        let url = request_url(&url, &[("REQUEST", "GetCapabilities")]);
        assert_eq!(url.query().unwrap(), "token=a%2Bb&REQUEST=GetCapabilities");
    }

    #[test]
    fn parses_legacy_wms_layer_and_inherited_bounds() {
        let xml = r#"<!DOCTYPE WMT_MS_Capabilities SYSTEM "http://example.invalid/WMS_MS_Capabilities.dtd">
            <WMT_MS_Capabilities version="1.1.1">
            <Capability><Request><GetMap><Format>image/png</Format></GetMap></Request>
            <Layer><SRS>EPSG:4326 EPSG:3857</SRS>
            <LatLonBoundingBox minx="100" miny="20" maxx="110" maxy="30"/>
            <Layer><Name>imagery</Name></Layer></Layer></Capability></WMT_MS_Capabilities>"#;
        let capabilities = parse(xml).unwrap();
        assert_eq!(capabilities.version, "1.1.1");
        assert_eq!(capabilities.layers[0].bounds, Some([100., 20., 110., 30.]));
        assert_eq!(
            crate::rasters::tile_extent("1/1/0.png").unwrap()[..2],
            ["0", "0"]
        );
    }

    #[test]
    #[ignore = "requires a local TCP listener"]
    fn fetches_capabilities_and_map_from_a_token_protected_service() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
            thread,
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = endpoint(&format!(
            "http://{}/wms?token=preview",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let fake_png = b"\x89PNG\r\n\x1a\n";
        let worker = thread::spawn(move || {
            for (operation, body) in [
                ("GetCapabilities", CAPABILITIES.as_bytes()),
                ("GetMap", fake_png.as_slice()),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let reader = BufReader::new(&mut stream);
                let headers: Vec<_> = reader
                    .lines()
                    .map(Result::unwrap)
                    .take_while(|line| !line.is_empty())
                    .collect();
                assert!(headers[0].contains("token=preview"));
                assert!(headers[0].contains(&format!("REQUEST={operation}")));
                if operation == "GetMap" {
                    assert!(headers[0].contains("CRS=EPSG%3A3857"));
                    assert!(headers[0].contains("LAYERS=roads"));
                    assert!(headers[0].contains("BBOX="));
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                stream.write_all(body).unwrap();
            }
        });
        let response = get(
            request_url(
                &endpoint,
                &[("SERVICE", "WMS"), ("REQUEST", "GetCapabilities")],
            ),
            4096,
        )
        .unwrap();
        let capabilities = parse(std::str::from_utf8(&response).unwrap()).unwrap();
        let services = Services::default();
        services.0.lock().unwrap().insert(
            "fixture".into(),
            Service {
                endpoint,
                version: capabilities.version,
                layer: capabilities.layers[0].name.clone(),
            },
        );
        assert_eq!(
            tile(&services, "fixture", "0/0/0.png").unwrap().unwrap(),
            fake_png
        );
        worker.join().unwrap();
    }
}
