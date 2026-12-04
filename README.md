# GIS 数据预览

Tauri 2 / Rust + Vue 3 / TypeScript，二维使用 MapLibre GL JS，三维使用 CesiumJS。

## 开发任务

1. **桌面渲染**。启动桌面壳，切换二维和三维，打开 XYZ、MVT 和 3D Tiles URL，检查图层显隐及移除。
2. **离线瓦片**。原生文件选择和数据目录授权，按请求读取 XYZ、MVT、3D Tiles，支持相对资源路径和取消。
3. **GDAL/PROJ**。链接原生库，打开 SHP、FlatGeobuf、GeoTIFF，处理坐标转换、视口过滤和按需栅格瓦片。使用真实 10 GB TIFF 验证首图和内存。
4. **内网 WMS**。读取 GetCapabilities、选择图层、保留 URL token，支持 1.1.1 和 1.3.0 的 EPSG:3857 PNG 输出。
5. **发行**。Windows x64、macOS arm64、Ubuntu x64 分别构建安装包并离线验收，检查 GDAL/PROJ、Cesium 资源和系统 WebView。

## 启动

- 安装依赖：`npm ci`
- 浏览器开发：`npm run dev`
- 桌面开发：`npm run tauri -- dev`
- 前端检查和构建：`npm run build`
- 单元测试：`npm test` 和 `cargo test --manifest-path src-tauri/Cargo.toml`

### 底图

顶部底图菜单适用于二维地图和三维场景，可选择 OpenStreetMap 街道、NASA ASTER 地形晕渲和 NASA Blue Marble 卫星影像。启动默认「无底图」，本地数据预览不会主动访问这些服务。在线底图显示各服务的署名，并按当前视口请求瓦片。

URL 入口接受 HTTP(S)。XYZ 和 MVT 输入包含 `{z}/{x}/{y}` 的模板，远程 MVT 暂时需要填写瓦片内部图层名。直连服务需允许跨源读取或同源访问。

桌面端可以通过「浏览…」选择本地瓦片目录，也可粘贴绝对路径。XYZ 默认 `{z}/{x}/{y}.png`，MVT 默认 `{z}/{x}/{y}.pbf`，可修改模板。MVT 可从目录内 `metadata.json` 读取内部图层名。3D Tiles 目录根部需要有 `tileset.json`。ZIP 样本需先解压。

成功添加的地址会按数据类型和来源保存在本机，每组最近 20 条。「最近使用」可恢复地址和该次配置，「清空」仅清除当前组。历史下拉列表会隐藏 URL 查询参数，选中后仍会恢复完整地址。

### 矢量、地形和模型

- 选择「矢量文件」打开 SHP、FGB、GeoJSON。Shapefile 的 `.shx`、`.dbf` 和 `.prj` 等配套文件放在同一目录。应用使用 GDAL 转换成 WGS 84 GeoJSON，并在二维地图上定位。缺少投影信息时可选择源坐标系。
- 选择「Cesium Terrain」打开包含 `layer.json` 的目录或服务 URL。地形在三维地球中显示，同时只启用一个地形来源。
- 选择「本地模型」打开 GLB、OBJ、FBX。模型使用独立视图，可以旋转、缩放、平移和重置视角。外部材质和纹理需在模型目录内。
- 文件或瓦片目录可拖入桌面窗口来填写数据来源。点击图层名称或「详情」，可查看并复制文件路径、目录路径或服务 URL。

### OSGB 原生预览（Windows）

选择「OSGB（独立窗口）」，浏览到工程目录并点击「打开 OSGB 预览」。支持根目录的 `Data.osgb`、`tileset.osgb`，以及 `Data/瓦片名/瓦片名.osgb` 结构。也可直接拖入已知的入口 `.osgb` 文件。保留原目录结构，让 OpenSceneGraph 找到相对路径引用的子瓦片和纹理。

独立窗口直接读取源文件，按场景中的层级加载细节。用鼠标旋转、平移和缩放，空格键重置视角。窗口以模型自身坐标显示，可断网打开。

GitHub Actions 将 OpenSceneGraph 运行时随 Windows 安装包分发。手动打包可通过 `-OsgDirectory` 指定包含 OpenSceneGraph 的 Conda 环境根目录或独立运行时目录。开发时可以通过 `GIS_PREVIEW_OSG_BIN` 指定包含 `osgviewer.exe` 及其运行库的目录。

### GeoTIFF 开发预览

桌面端选择 GeoTIFF，通过「浏览…」选取文件，或填写文件绝对路径。默认读取文件坐标系，也可手动指定 EPSG:4326 或 EPSG:3857。应用按视野读取并生成 256 × 256 的 EPSG:3857 PNG 瓦片。带 RGB 标记的影像使用对应波段，其余使用第一波段，输出为 8 位预览。如果数据的透明度存放在未标为 Alpha 的末波段，可手动启用「将末波段用作透明度」。

当前实现调用 GDAL 3.7+ 的 `gdalinfo`、`gdalwarp`、`gdal_translate` 和 `ogr2ogr`。应用优先使用打包资源中的 GDAL。开发环境可从 PATH 或 `GIS_PREVIEW_GDAL_BIN` 读取命令，若 PROJ 数据未自动找到，将 `PROJ_DATA` 指向含有 `proj.db` 的目录。

### WMS

在桌面端选择「WMS 服务」，输入完整 URL，点击「读取服务图层」，然后选择图层并添加。应用通过桌面后端访问服务，URL 的 token 等自定义查询参数会传给 GetCapabilities 和 GetMap。需要服务支持 EPSG:3857 和 PNG。

### Windows x64 安装包

正式发行由 [GitHub Actions](.github/workflows/windows-release.yml) 构建。`main`、`master`、Pull Request 和手动运行会执行测试并生成可下载的 Windows x64 工件。推送与应用版本一致的 `v*` 标签（例如 `v0.0.3`）时，安装包和 SHA-256 文件会发布到 GitHub Releases。当前工作流使用系统 WebView2，GDAL/PROJ 随包提供。

本地调试打包时，先运行 `npm ci`，再从项目根目录执行下方命令。

```powershell
./scripts/package-windows.ps1 -GdalDirectory D:/tools/gdal
```

脚本会从指定的 x64 GDAL 发行目录收集命令、DLL 和数据，并默认将 WebView2 离线安装程序内置在 NSIS 安装包中。安装包输出到 `src-tauri/target/release/bundle/nsis`。如部署环境统一提供 WebView2，可用 `-ExternalWebView` 生成体积较小的变体。

### Linux x64 安装包

使用 Linux x64 Docker 引擎，以 Ubuntu 24.04 为构建基线。从 Windows PowerShell 执行：

```powershell
$project = (Get-Location).Path
$out = Join-Path $project 'src-tauri/target/linux-artifacts'
New-Item -ItemType Directory -Force $out | Out-Null
docker build -t gis-data-preview-linux-build -f scripts/Dockerfile.linux scripts
docker run --rm --mount "type=bind,source=$project,target=/project,readonly" --mount "type=bind,source=$out,target=/out" gis-data-preview-linux-build
```

容器生成 Ubuntu x64 的 `.deb`，打包 GDAL/PROJ 数据和原生库。运行仍依赖目标系统的 GTK 和 WebKitGTK。

macOS arm64 需在 Apple Silicon 构建环境中打包并验收 GDAL/PROJ 与 WKWebView。

