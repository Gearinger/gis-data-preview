<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { Map, NavigationControl } from 'maplibre-gl'
import type { Cesium3DTileset, EllipsoidTerrainProvider, ImageryLayer, TerrainProvider, Viewer } from 'cesium'
import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { historyLabel, readHistory, rememberSource, writeHistory } from './sourceHistory'
import type { RecentSource, SourceKind } from './sourceHistory'
import { renderWindowLabels, renderWindowsFor } from './renderWindows'
import type { RenderWindow } from './renderWindows'
import { basemaps, basemapInsertionPoint, basemapLayerId, defaultBasemap, getBasemap } from './basemaps'
import type { BasemapId } from './basemaps'
import { terrainBaseUrl } from './sourceUrls'
import type { TileEdits, TileInspector as TilesetInspector } from './tileInspector'

type Kind = SourceKind
type Layer = {
  id: string
  label: string
  address: string
  internalName?: string
  fileTemplate?: string
  sourceCrs?: string
  kind: Kind
  renderWindow: RenderWindow
  visible: boolean
  local: boolean
  mounted?: boolean
  sourceLayers?: number
  resourceUrl?: string
  bounds?: [number, number, number, number]
  imagery?: ImageryLayer
  tileset?: Cesium3DTileset
  tileEdits?: TileEdits
  tileInspector?: TilesetInspector
  tileFailure?: string
  terrain?: TerrainProvider
}
type TileMetadata = { minzoom?: number; maxzoom?: number; bounds?: [number, number, number, number]; names: string[] }
type WmsLayer = { name: string; title: string; bounds: Layer['bounds'] | null }
type WmsCapabilities = { version: string; layers: WmsLayer[] }

const mapElement = ref<HTMLElement>()
const sceneElement = ref<HTMLElement>()
const TileInspector = defineAsyncComponent(() => import('./TileInspector.vue'))
const nodePanel = shallowRef<{ viewer: Viewer; controller: TilesetInspector; edits: TileEdits }>()
const nodeLayer = computed(() => layers.value.find(layer => layer.tileInspector === nodePanel.value?.controller && !!layer.tileInspector))
function toggleNodes(layer?: Layer) {
  if (nodePanel.value && (!layer || layer.tileInspector === nodePanel.value.controller)) {
    nodePanel.value = undefined
    return
  }
  const selected = layer ?? layers.value.find(candidate => candidate.tileInspector)
  if (scene && selected?.tileInspector && selected.tileEdits) {
    nodePanel.value = { viewer: scene, controller: selected.tileInspector, edits: selected.tileEdits }
  }
}
const ModelView = defineAsyncComponent(() => import('./ModelView.vue'))
const mode = ref<RenderWindow>('2d')
const lastOsg = shallowRef<{ path: string; unlit: boolean }>()
const activeModelId = ref('')
const addOpen = ref(true)
const detail = shallowRef<Layer>()
const detailDialog = ref<HTMLDialogElement>()
const detailAddress = ref<HTMLTextAreaElement>()
const copyStatus = ref('')
const dragging = ref(false)
let endDropListener: (() => void) | undefined
let endOsgbErrorListener: (() => void) | undefined
const kind = ref<Kind>('xyz')
const requestedWindow = ref<RenderWindow>()
const sourceWindows = computed(() => renderWindowsFor(kind.value))
const sourceWindow = computed({
  get: () => {
    const selected = requestedWindow.value ?? mode.value
    return sourceWindows.value.includes(selected) ? selected : sourceWindows.value[0]
  },
  set: (value: RenderWindow) => { requestedWindow.value = value },
})
watch(kind, () => { requestedWindow.value = undefined })
const address = ref('')
const sourceLayer = ref('')
const local = ref(false)
const fileTemplate = ref('')
const desktop = isTauri()
const error = ref('')
const sceneError = ref('')
const busy = ref(false)
const layers = shallowRef<Layer[]>([])
const pointer = ref('')
const selectedBasemap = ref<BasemapId>(defaultBasemap)
const sourceCrs = ref<RecentSource['sourceCrs']>('')
const useLastBandAsAlpha = ref(false)
const picking = ref(false)
const osgbUnlit = ref(false)
const historyWarning = ref('')
const history = shallowRef(readHistory())
const isFileKind = (value: Kind) => value === 'geotiff' || value === 'vector' || value === 'model'
const isFileSource = computed(() => isFileKind(kind.value))
const isLocalSource = computed(() => isFileSource.value || kind.value === 'osgb' || (kind.value !== 'wms' && local.value))
const historyKey = computed(() => kind.value + (isLocalSource.value ? ':local' : ':url'))
const recentSources = computed(() => history.value[historyKey.value] ?? [])
const discoveringWms = ref(false)
const wms = shallowRef<WmsCapabilities & { address: string }>()
const currentWms = computed(() => wms.value?.address === address.value.trim() ? wms.value : undefined)
const selectedWmsLayer = computed(() => currentWms.value?.layers.find(layer => layer.name === sourceLayer.value))
const labels = {
  geotiff: 'GeoTIFF', vector: '矢量文件（SHP / FGB / GeoJSON）', xyz: 'XYZ 影像', mvt: 'MVT 矢量',
  wms: 'WMS 服务', '3dtiles': '3D Tiles', terrain: 'Cesium Terrain', osgb: 'OSGB（独立窗口）', model: '本地模型（GLB / OBJ / FBX）',
}
const activeModel = computed(() => layers.value.find(layer => layer.id === activeModelId.value))
function layerFormat(layer: Layer) {
  const extension = layer.label.split('.').at(-1)?.toLowerCase()
  if (layer.kind === 'vector' || layer.kind === 'model') {
    if (extension === 'geojson' || extension === 'json') return 'GeoJSON'
    if (extension) return extension.toUpperCase()
  }
  return labels[layer.kind]
}
let map: Map | undefined
let mapReady = false
let scene: Viewer | undefined
let ellipsoid: EllipsoidTerrainProvider | undefined
let terrainBasemap: ImageryLayer | undefined
let disposed = false

async function fillDroppedPath(paths: string[]) {
  if (busy.value || picking.value) return
  addOpen.value = true
  error.value = ''
  if (paths.length !== 1) {
    error.value = '请一次拖入一个文件或目录。'
    return
  }
  try {
    const format = await invoke<Kind | 'directory' | null>('identify_source_path', { path: paths[0] })
    if (!format) throw new Error('无法识别此文件类型，请在数据类型中选择。')
    kind.value = format === 'directory' ? (kind.value === 'mvt' ? 'mvt' : 'xyz') : format
    local.value = true
    address.value = paths[0]
    sourceCrs.value = ''
    useLastBandAsAlpha.value = false
  } catch (cause) {
    error.value = String(cause)
  }
}

async function browse() {
  if (picking.value || busy.value) return
  const selectedGroup = historyKey.value
  picking.value = true
  error.value = ''
  try {
    const selected = await invoke<string | null>('choose_source_path', { kind: kind.value })
    if (selected && selectedGroup === historyKey.value) address.value = selected
  } catch (cause) {
    error.value = String(cause)
  } finally {
    picking.value = false
  }
}

async function discoverWms() {
  if (discoveringWms.value || busy.value) return
  const requested = address.value.trim()
  discoveringWms.value = true
  error.value = ''
  try {
    const capabilities = await invoke<WmsCapabilities>('discover_wms', { address: requested })
    if (kind.value !== 'wms' || address.value.trim() !== requested) return
    wms.value = { ...capabilities, address: requested }
    if (!selectedWmsLayer.value) sourceLayer.value = capabilities.layers[0].name
  } catch (cause) {
    error.value = String(cause)
  } finally {
    discoveringWms.value = false
  }
}

function selectRecent(event: Event) {
  const select = event.target as HTMLSelectElement
  const entry = recentSources.value[select.selectedIndex - 1]
  if (entry) {
    address.value = entry.address
    fileTemplate.value = entry.fileTemplate
    sourceLayer.value = entry.sourceLayer
    sourceCrs.value = entry.sourceCrs
    useLastBandAsAlpha.value = entry.useLastBandAsAlpha
    error.value = ''
  }
  select.selectedIndex = 0
}

function persistHistory(next: typeof history.value) {
  historyWarning.value = writeHistory(next) ? '' : '历史记录仅在本次运行中保留。'
  history.value = next
}

function clearRecent() {
  const next = { ...history.value }
  delete next[historyKey.value]
  persistHistory(next)
}

onMounted(() => {
  if (desktop) {
    void listen<string>('osgb-preview-error', ({ payload }) => {
      error.value = payload
    }).then(unlisten => {
      if (disposed) unlisten()
      else endOsgbErrorListener = unlisten
    }).catch(cause => console.warn('OSGB diagnostics unavailable', cause))
    void getCurrentWebview().onDragDropEvent(({ payload }) => {
      dragging.value = payload.type === 'over' || payload.type === 'enter'
      if (payload.type === 'drop') void fillDroppedPath(payload.paths)
    }).then(unlisten => {
      if (disposed) unlisten()
      else endDropListener = unlisten
    }).catch(cause => console.warn('File drop unavailable', cause))
  }
  try {
    map = new Map({
      container: mapElement.value!, center: [104, 35], zoom: 3,
      style: { version: 8, sources: {}, layers: [{ id: 'background', type: 'background', paint: { 'background-color': '#dce6e3' } }] },
    })
    map.addControl(new NavigationControl(), 'top-right')
    map.once('style.load', () => { mapReady = true; updateMapBasemap() })
    map.on('mousemove', event => {
      pointer.value = event.lngLat.lng.toFixed(5) + '°, ' + event.lngLat.lat.toFixed(5) + '°'
    })
    map.on('error', event => { error.value = '二维地图加载失败。' + event.error.message })
  } catch (cause) {
    error.value = '无法启动二维地图。' + String(cause)
  }
})

function updateMapBasemap() {
  if (!map || !mapReady) return
  if (map.getLayer(basemapLayerId)) map.removeLayer(basemapLayerId)
  if (map.getSource(basemapLayerId)) map.removeSource(basemapLayerId)
  if (mode.value !== '2d') return
  const preset = getBasemap(selectedBasemap.value)
  if (!preset) return
  const before = basemapInsertionPoint(map.getStyle().layers.map(layer => layer.id))
  map.addSource(basemapLayerId, {
    type: 'raster', tiles: [preset.url], tileSize: 256, maxzoom: preset.maxZoom, attribution: preset.attribution,
  })
  map.addLayer({ id: basemapLayerId, type: 'raster', source: basemapLayerId }, before)
}

function replaceGlobeBasemap(next?: ImageryLayer) {
  if (!scene) return
  if (terrainBasemap) scene.imageryLayers.remove(terrainBasemap)
  terrainBasemap = next
}

async function updateGlobeBasemap() {
  if (!scene) return
  const selected = selectedBasemap.value
  const preset = getBasemap(selected)
  if (!preset || mode.value !== '3d') {
    replaceGlobeBasemap()
    return
  }
  const { UrlTemplateImageryProvider, WebMercatorTilingScheme, Credit } = await import('cesium')
  if (disposed || selected !== selectedBasemap.value || mode.value !== '3d' || !scene) return
  const provider = new UrlTemplateImageryProvider({
    url: preset.url, maximumLevel: preset.maxZoom, tilingScheme: new WebMercatorTilingScheme(),
    credit: new Credit(preset.attribution, true),
  })
  replaceGlobeBasemap(scene.imageryLayers.addImageryProvider(provider, 0))
}

watch([selectedBasemap, mode], () => {
  updateMapBasemap()
  void updateGlobeBasemap().catch(cause => { error.value = String(cause) })
})

async function show(view: '2d' | '3d') {
  mode.value = view
  await nextTick()
  if (view === '2d') {
    map?.resize()
    return
  }
  if (!scene) {
    const { Viewer, EllipsoidTerrainProvider, Color, RequestScheduler } = await import('cesium')
    await import('cesium/Build/Cesium/Widgets/widgets.css')
    if (disposed) return
    if (!scene) {
      // Large B3DM loads can overlap network copies, image decoding, and GPU uploads.
      RequestScheduler.maximumRequestsPerServer = Math.min(RequestScheduler.maximumRequestsPerServer, 6)
      ellipsoid = new EllipsoidTerrainProvider()
      scene = new Viewer(sceneElement.value!, {
        baseLayer: false, terrainProvider: ellipsoid,
        baseLayerPicker: false, geocoder: false, animation: false, timeline: false,
        homeButton: false, sceneModePicker: false, navigationHelpButton: false,
        selectionIndicator: false, infoBox: false, showRenderLoopErrors: false,
        msaaSamples: 1,
      })
      scene.scene.renderError.addEventListener((_scene, cause) => {
        if (!sceneError.value) {
          sceneError.value = '三维渲染已停止。' + (cause instanceof Error ? cause.message : String(cause)) + tileMemorySummary()
        }
      })
      scene.canvas.addEventListener('webglcontextlost', () => {
        sceneError.value = '三维图形上下文已丢失，可以重新加载场景。' + tileMemorySummary()
      }, { once: true })
      scene.scene.globe.baseColor = Color.fromCssColorString('#587472')
      await updateGlobeBasemap()
    }
  }
  if (disposed || !scene) return
  for (const layer of [...layers.value].reverse()) {
    if (layer.renderWindow === '3d' && ['xyz', 'geotiff', 'wms'].includes(layer.kind)) await attachImagery(layer, scene, true)
  }
  scene?.resize()
}

async function attachImagery(layer: Layer, viewer: Viewer, requireRegistered = false) {
  if (!layer.resourceUrl || layer.imagery) return
  const { UrlTemplateImageryProvider, WebMercatorTilingScheme, Rectangle } = await import('cesium')
  if (disposed || viewer !== scene || viewer.isDestroyed() || layer.imagery || (requireRegistered && !layers.value.includes(layer))) return
  const provider = new UrlTemplateImageryProvider({
    url: layer.resourceUrl,
    tilingScheme: new WebMercatorTilingScheme(),
    rectangle: layer.bounds ? Rectangle.fromDegrees(...layer.bounds) : undefined,
    maximumLevel: layer.kind === 'geotiff' ? 22 : undefined,
  })
  layer.imagery = viewer.imageryLayers.addImageryProvider(provider)
  layer.imagery.show = layer.visible
}

function tileMemorySummary() {
  const bytes = layers.value.reduce((total, layer) => total + (layer.tileset?.totalMemoryUsageInBytes ?? 0), 0)
  return bytes > 0 ? ` Cesium 已统计的瓦片内存约 ${Math.round(bytes / 1024 ** 2)} MiB。` : ''
}

async function attachTileset(layer: Layer, viewer: Viewer, reducedDetail = false) {
  function reportFailure(message: string) {
    if (!layer.tileFailure) {
      layer.tileFailure = message.split(/\r?\n/)[0].replace(/https?:\/\/[^\s]+/g, '[瓦片地址]').slice(0, 180) || '读取失败'
      layers.value = [...layers.value]
    }
  }
  const [{ Cesium3DTileset }, { inspectTileset, createTileEdits }] = await Promise.all([import('cesium'), import('./tileInspector')])
  const tileset = await Cesium3DTileset.fromUrl(layer.resourceUrl!, {
    maximumScreenSpaceError: reducedDetail ? 48 : 24,
    cacheBytes: (reducedDetail ? 128 : 256) * 1024 * 1024,
    maximumCacheOverflowBytes: 128 * 1024 * 1024,
    preloadFlightDestinations: false,
  })
  if (disposed || viewer.isDestroyed() || viewer !== scene) {
    tileset.destroy()
    return
  }
  tileset.tileFailed.addEventListener(({ message }) => reportFailure(message))
  tileset.show = layer.visible
  viewer.scene.primitives.add(tileset)
  layer.tileset = tileset
  layer.tileEdits ??= createTileEdits()
  layer.tileInspector = inspectTileset(viewer, tileset, layer.tileEdits)
}

async function restoreScene() {
  if (busy.value) return
  busy.value = true
  sceneError.value = ''
  try {
    const camera = scene?.camera
    const view = camera && {
      destination: camera.positionWC.clone(),
      orientation: { direction: camera.directionWC.clone(), up: camera.upWC.clone() },
    }
    nodePanel.value = undefined
    for (const layer of layers.value) layer.tileInspector?.destroy()
    scene?.destroy()
    scene = undefined
    terrainBasemap = undefined
    for (const layer of layers.value) {
      layer.imagery = undefined
      layer.tileset = undefined
      layer.tileInspector = undefined
      layer.tileFailure = undefined
    }
    await show('3d')
    const viewer = scene as Viewer | undefined
    if (!viewer || disposed) return
    selectTerrain(layers.value.find(layer => layer.terrain && layer.visible)?.id)
    if (view) viewer.camera.setView(view)
    for (const layer of [...layers.value].reverse()) {
      if (layer.kind !== '3dtiles' || !layer.resourceUrl) continue
      try {
        await attachTileset(layer, viewer, true)
      } catch {
        layer.tileFailure = '重新加载失败'
      }
      if (!layers.value.includes(layer) && layer.tileset && !viewer.isDestroyed()) {
        layer.tileInspector?.destroy()
        viewer.scene.primitives.remove(layer.tileset)
      }
    }
    layers.value = [...layers.value]
  } catch (cause) {
    sceneError.value = '无法恢复三维场景。' + String(cause)
  } finally {
    busy.value = false
  }
}

async function changeView(view: '2d' | '3d') {
  error.value = ''
  try {
    await show(view)
  } catch (cause) {
    error.value = '无法启动三维场景。' + String(cause)
  }
}

function mapLayerIds(layer: Layer) {
  if (layer.renderWindow !== '2d') return []
  if (layer.kind !== 'mvt' && layer.kind !== 'vector') return [layer.id]
  return Array.from({ length: layer.sourceLayers ?? 0 }, (_, index) =>
    ['fill', 'line', 'point'].map(suffix => layer.id + '-' + index + '-' + suffix)).flat()
}

async function readMvtMetadata(base: string): Promise<TileMetadata | undefined> {
  const response = await fetch(base + 'metadata.json')
  if (!response.ok) return
  const metadata = await response.json()
  const details = typeof metadata.json === 'string' ? JSON.parse(metadata.json) : metadata
  const names: string[] = Array.isArray(details.vector_layers)
    ? details.vector_layers.map((entry: { id?: string }) => entry.id).filter((id: unknown): id is string => typeof id === 'string' && !!id)
    : []
  const bounds = (typeof metadata.bounds === 'string' ? metadata.bounds.split(',') : metadata.bounds)?.map(Number)
  return {
    names,
    minzoom: Number.isFinite(+metadata.minzoom) ? +metadata.minzoom : undefined,
    maxzoom: Number.isFinite(+metadata.maxzoom) ? +metadata.maxzoom : undefined,
    bounds: bounds?.length === 4 && bounds.every(Number.isFinite) ? bounds : undefined,
  }
}

async function addMapLayer(layer: Layer, url: string, names: string[], metadata?: TileMetadata) {
  if (!map || !mapReady) throw new Error('二维地图尚未就绪。')
  if (layer.kind === 'xyz' || layer.kind === 'geotiff' || layer.kind === 'wms') {
    map.addSource(layer.id, { type: 'raster', tiles: [url], tileSize: 256, bounds: layer.bounds,
      maxzoom: layer.kind === 'geotiff' ? 22 : undefined })
    map.addLayer({ id: layer.id, type: 'raster', source: layer.id })
    if (layer.bounds) zoomToBounds(layer.bounds)
    return
  }
  const styleLayers = layer.kind === 'vector' ? [undefined] : names
  layer.sourceLayers = styleLayers.length
  if (layer.kind === 'vector') {
    map.addSource(layer.id, { type: 'geojson', data: url })
  } else {
    map.addSource(layer.id, { type: 'vector', tiles: [url], minzoom: metadata?.minzoom, maxzoom: metadata?.maxzoom })
  }
  styleLayers.forEach((name, index) => {
    const common = { source: layer.id, ...(name ? { 'source-layer': name } : {}) }
    const [fill, line, point] = mapLayerIds(layer).slice(index * 3, index * 3 + 3)
    map!.addLayer({ ...common, id: fill, type: 'fill', filter: ['==', '$type', 'Polygon'],
      paint: { 'fill-color': '#208b76', 'fill-opacity': 0.35, 'fill-outline-color': '#176353' } })
    map!.addLayer({ ...common, id: line, type: 'line', filter: ['==', '$type', 'LineString'],
      paint: { 'line-color': '#1b586c', 'line-width': 1.8 } })
    map!.addLayer({ ...common, id: point, type: 'circle', filter: ['==', '$type', 'Point'],
      paint: { 'circle-color': '#176353', 'circle-radius': 4, 'circle-stroke-width': 1, 'circle-stroke-color': '#fff' } })
  })
  if (layer.kind === 'vector') {
    const source = map.getSource<import('maplibre-gl').GeoJSONSource>(layer.id)
    const bounds = await source?.getBounds()
    if (bounds && !bounds.isEmpty() && map?.getSource(layer.id)) {
      layer.bounds = [...bounds.getSouthWest().toArray(), ...bounds.getNorthEast().toArray()]
      zoomToBounds(layer.bounds)
    }
  }
  if (metadata?.bounds) {
    layer.bounds = metadata.bounds
    zoomToBounds(layer.bounds)
  }
}

async function addLayer() {
  if (busy.value || picking.value) return
  busy.value = true
  error.value = ''
  let layer: Layer | undefined
  try {
    const entered = address.value.trim()
    const submittedGroup = historyKey.value
    const submitted: RecentSource = {
      address: entered,
      fileTemplate: fileTemplate.value.trim(),
      sourceLayer: sourceLayer.value.trim(),
      sourceCrs: sourceCrs.value,
      useLastBandAsAlpha: useLastBandAsAlpha.value,
    }
    const isLocal = isLocalSource.value
    const selectedKind = kind.value
    const renderWindow = sourceWindow.value
    if (selectedKind === 'osgb') {
      await openOsg({ path: entered, unlit: osgbUnlit.value })
      history.value = rememberSource(history.value, submittedGroup, submitted)
      historyWarning.value = writeHistory(history.value) ? '' : '无法保存最近使用的地址。'
      return
    }
    const parsed = isLocal ? undefined : new URL(entered)
    if (parsed && !['http:', 'https:'].includes(parsed.protocol)) throw new Error('请输入 HTTP 或 HTTPS 地址。')
    const template = isLocal ? submitted.fileTemplate || (selectedKind === 'mvt' ? '{z}/{x}/{y}.pbf' : '{z}/{x}/{y}.png') : entered
    if (['xyz', 'mvt'].includes(selectedKind) && !['{z}', '{x}', '{y}'].every(token => template.includes(token))) {
      throw new Error('瓦片模板需要包含 {z}、{x} 和 {y}。')
    }
    const internalName = sourceLayer.value.trim()
    layer = {
      id: crypto.randomUUID(),
      label: (kind.value === 'mvt' && internalName) || parsed?.host || entered.split(/[\\/]/).filter(Boolean).at(-1) || entered,
      kind: selectedKind, renderWindow, visible: true, local: isLocal, address: entered,
      sourceCrs: submitted.sourceCrs,
      internalName: selectedKind === 'mvt' ? internalName : undefined,
      fileTemplate: isLocal && ['xyz', 'mvt'].includes(selectedKind) ? template : undefined,
    }
    let resourceUrl = template
    let metadata: TileMetadata | undefined
    if (layer.kind === 'wms') {
      const capabilities = currentWms.value
      const selection = selectedWmsLayer.value
      if (!capabilities || !selection) throw new Error('请读取服务并选择 WMS 图层。')
      await invoke('mount_wms', { id: layer.id, address: entered, version: capabilities.version, layer: selection.name })
      layer.mounted = true
      layer.label = selection.title
      layer.internalName = selection.name
      layer.bounds = selection.bounds ?? undefined
      resourceUrl = convertFileSrc(layer.id, 'gisdata') + '/{z}/{x}/{y}.png'
    } else if (layer.local) {
      let entry = template
      if (layer.kind === 'geotiff') {
        layer.bounds = await invoke('mount_raster', {
          id: layer.id, path: entered, sourceCrs: sourceCrs.value || null,
          useLastBandAsAlpha: useLastBandAsAlpha.value,
        })
        entry = '{z}/{x}/{y}.png'
      } else if (layer.kind === 'vector') {
        await invoke('mount_vector', { id: layer.id, path: entered, sourceCrs: submitted.sourceCrs || null })
        entry = 'preview.geojson'
      } else if (layer.kind === 'model') {
        entry = encodeURIComponent(await invoke<string>('mount_model', { id: layer.id, path: entered }))
      } else {
        await invoke('mount_directory', { id: layer.id, path: entered })
        if (layer.kind === '3dtiles') entry = 'tileset.json'
        if (layer.kind === 'terrain') entry = ''
      }
      layer.mounted = true
      const base = convertFileSrc(layer.id, 'gisdata') + '/'
      resourceUrl = base + entry
      if (layer.kind === 'mvt') metadata = await readMvtMetadata(base)
    }
    layer.resourceUrl = resourceUrl
    if (layer.kind === '3dtiles') {
      await show('3d')
      if (disposed || !scene) return
      await attachTileset(layer, scene)
    } else if (layer.kind === 'terrain') {
      await show('3d')
      const { CesiumTerrainProvider, Resource } = await import('cesium')
      const resource = new Resource({ url: terrainBaseUrl(resourceUrl).href })
      try {
        const manifest = await resource.getDerivedResource({ url: 'layer.json' }).fetchJson()
        if (Array.isArray(manifest?.bounds) && manifest.bounds.length === 4
          && manifest.bounds.every(Number.isFinite)
          && manifest.bounds[0] < manifest.bounds[2] && manifest.bounds[1] < manifest.bounds[3]) {
          layer.bounds = manifest.bounds as NonNullable<Layer['bounds']>
        }
      } catch (cause) {
        if (layer.local) throw new Error('无法读取地形目录中的 layer.json。')
        throw cause
      }
      layer.terrain = await CesiumTerrainProvider.fromUrl(resource)
    } else if (layer.kind === 'model') {
      activeModelId.value = layer.id
      mode.value = 'model'
    } else if (renderWindow === '3d') {
      await show('3d')
      if (scene) await attachImagery(layer, scene)
    } else {
      await show('2d')
      const names = internalName ? [internalName] : metadata?.names ?? []
      if (layer.kind === 'mvt' && !names.length) throw new Error('请输入 MVT 内部图层名。')
      if (layer.kind === 'mvt') layer.internalName = names.join('、')
      await addMapLayer(layer, resourceUrl, names, metadata)
    }
    layers.value = [layer, ...layers.value]
    if (layer.terrain) selectTerrain(layer.id)
    persistHistory(rememberSource(history.value, submittedGroup, submitted))
    if (address.value.trim() === entered && historyKey.value === submittedGroup) address.value = ''
    if (layer.tileset) void scene?.zoomTo(layer.tileset)
    if (layer.renderWindow === '3d' && layer.bounds) void locateBoundedLayer(layer)
  } catch (cause) {
    if (layer) releaseLayer(layer)
    error.value = cause instanceof Error ? cause.message : String(cause)
  } finally {
    busy.value = false
  }
}

function toggleLayer(layer: Layer) {
  const visible = !layer.visible
  if (layer.terrain) {
    selectTerrain(visible ? layer.id : undefined)
    return
  }
  if (layer.tileset) layer.tileset.show = visible
  else for (const id of mapLayerIds(layer)) map?.setLayoutProperty(id, 'visibility', visible ? 'visible' : 'none')
  if (layer.imagery) layer.imagery.show = visible
  layers.value = layers.value.map(item => item.id === layer.id ? { ...item, visible } : item)
}

function releaseLayer(layer: Layer) {
  if (layer.tileInspector && nodePanel.value?.controller === layer.tileInspector) nodePanel.value = undefined
  layer.tileInspector?.destroy()
  if (layer.imagery) scene?.imageryLayers.remove(layer.imagery)
  if (layer.tileset) scene?.scene.primitives.remove(layer.tileset)
  else {
    for (const id of mapLayerIds(layer)) if (map?.getLayer(id)) map.removeLayer(id)
    if (map?.getSource(layer.id)) map.removeSource(layer.id)
  }
  if (layer.mounted) {
    const command = layer.kind === 'wms' ? 'unmount_wms' : layer.kind === 'geotiff'
      ? 'unmount_raster' : layer.kind === 'vector' ? 'unmount_vector' : 'unmount_directory'
    void invoke(command, { id: layer.id }).catch(cause => { error.value = String(cause) })
  }
}

function selectTerrain(id?: string) {
  const active = layers.value.find(layer => layer.id === id)
  if (scene && ellipsoid) scene.terrainProvider = active?.terrain ?? ellipsoid
  layers.value = layers.value.map(layer => layer.terrain ? { ...layer, visible: layer.id === id } : layer)
}

async function openOsg(source: { path: string; unlit: boolean }) {
  await invoke('open_osgb', source)
  lastOsg.value = source
  mode.value = 'osg'
}

async function reopenOsg() {
  if (busy.value || !lastOsg.value) return
  busy.value = true
  error.value = ''
  try {
    await openOsg(lastOsg.value)
  } catch (cause) {
    error.value = String(cause)
  } finally {
    busy.value = false
  }
}

async function selectWindow(event: Event) {
  const select = event.target as HTMLSelectElement
  const selected = select.value as RenderWindow
  if (selected === '2d' || selected === '3d') await changeView(selected)
  else if (selected === 'model' && activeModel.value) selectModel(activeModel.value)
  else if (selected === 'osg') {
    if (lastOsg.value) {
      await reopenOsg()
    } else {
      mode.value = 'osg'
      kind.value = 'osgb'
      addOpen.value = true
    }
  }
  select.value = mode.value
}

function selectModel(layer: Layer) {
  activeModelId.value = layer.id
  mode.value = 'model'
}

async function viewDetails(layer: Layer) {
  detail.value = layer
  copyStatus.value = ''
  await nextTick()
  detailDialog.value?.showModal()
}

async function copyAddress() {
  if (!detail.value) return
  try {
    await navigator.clipboard.writeText(detail.value.address)
    copyStatus.value = '已复制'
  } catch {
    detailAddress.value?.focus()
    detailAddress.value?.select()
    copyStatus.value = '已选中地址'
  }
}

function zoomToBounds(bounds: NonNullable<Layer['bounds']>) {
  map?.fitBounds(bounds, { padding: 48, maxZoom: 18, duration: 0 })
}

async function locateBoundedLayer(layer: Layer) {
  const bounds = layer.bounds
  if (!bounds) return
  if (layer.renderWindow === '3d') {
    if (mode.value !== '3d') await changeView('3d')
    const { Rectangle } = await import('cesium')
    scene?.camera.flyTo({ destination: Rectangle.fromDegrees(...bounds) })
  } else {
    if (mode.value !== '2d') await changeView('2d')
    zoomToBounds(bounds)
  }
}

function removeLayer(layer: Layer) {
  releaseLayer(layer)
  layers.value = layers.value.filter(item => item.id !== layer.id)
  if (layer.terrain && layer.visible) selectTerrain()
  if (activeModelId.value === layer.id) {
    activeModelId.value = layers.value.find(item => item.kind === 'model')?.id ?? ''
    if (mode.value === 'model' && !activeModelId.value) void changeView('2d')
  }
}

function moveLayerUp(index: number) {
  if (index === 0) return
  const ordered = [...layers.value]
  const [selected] = ordered.splice(index, 1)
  ordered.splice(index - 1, 0, selected)
  for (const layer of [...ordered].reverse()) {
    for (const id of mapLayerIds(layer)) map?.moveLayer(id)
    if (layer.imagery) scene?.imageryLayers.raiseToTop(layer.imagery)
  }
  layers.value = ordered
}

onBeforeUnmount(() => {
  disposed = true
  endDropListener?.()
  endOsgbErrorListener?.()
  map?.remove()
  for (const layer of layers.value) layer.tileInspector?.destroy()
  scene?.destroy()
})
</script>

<template>
  <header>
    <strong>GIS 数据预览</strong>
    <nav aria-label="地图视图">
      <select v-if="mode === '2d' || mode === '3d'" v-model="selectedBasemap" class="basemap-picker" aria-label="底图">
        <option value="none">无底图</option>
        <option v-for="(preset, id) in basemaps" :key="id" :value="id">{{ preset.label }}</option>
      </select>
      <select class="render-window-picker" aria-label="当前渲染窗口" :value="mode" :disabled="busy" @change="selectWindow">
        <option value="2d">{{ renderWindowLabels['2d'] }}</option>
        <option value="3d">{{ renderWindowLabels['3d'] }}</option>
        <option v-if="activeModel" value="model">{{ renderWindowLabels.model }}</option>
        <option v-if="desktop" value="osg">{{ renderWindowLabels.osg }}</option>
      </select>
    </nav>
  </header>
  <main>
    <aside>
      <div class="sidebar-toolbar">
        <button type="button" class="add-toggle" :aria-expanded="addOpen" aria-controls="source-form" @click="addOpen = !addOpen">
          <span>{{ addOpen ? '−' : '+' }}</span> 添加数据
        </button>
      </div>
      <form v-show="addOpen" id="source-form" @submit.prevent="addLayer">
        <label>数据类型
          <select v-model="kind">
            <template v-for="(label, key) in labels" :key="key">
              <option v-if="desktop || (!isFileKind(key) && key !== 'wms' && key !== 'osgb')" :value="key">{{ label }}</option>
            </template>
          </select>
        </label>
        <label v-if="sourceWindows.length > 1">渲染窗口
          <select v-model="sourceWindow" :disabled="busy || picking">
            <option v-for="window in sourceWindows" :key="window" :value="window">{{ renderWindowLabels[window] }}</option>
          </select>
        </label>
        <label v-if="desktop && !isFileSource && kind !== 'wms' && kind !== 'osgb'">来源
          <select v-model="local">
            <option :value="false">服务 URL</option>
            <option :value="true">本地目录</option>
          </select>
        </label>
        <div class="address-field">
          <label for="source-address">{{ isFileSource ? '文件路径' : isLocalSource ? '目录路径' : '服务地址' }}</label>
          <div class="address-actions">
            <input id="source-address" v-model="address" type="text" required :placeholder="kind === 'osgb' ? '选择 OSGB 工程目录或拖入入口文件' : isFileSource ? '选择文件或粘贴完整路径' : isLocalSource ? '选择瓦片目录' : kind === 'wms' ? 'https://…/wms' : kind === '3dtiles' ? 'https://…/tileset.json' : kind === 'terrain' ? 'https://…/layer.json' : 'https://…/{z}/{x}/{y}'">
            <button v-if="desktop && isLocalSource" type="button" :disabled="busy || picking" @click="browse">浏览…</button>
          </div>
        </div>
        <div v-if="recentSources.length" class="address-actions">
          <select aria-label="最近使用的地址" :disabled="busy || picking" @change="selectRecent">
            <option value="">最近使用</option>
            <option v-for="(entry, index) in recentSources" :key="entry.address" :value="index">{{ historyLabel(entry, isLocalSource) }}</option>
          </select>
          <button type="button" aria-label="清空当前类型的历史" :disabled="busy || picking" @click="clearRecent">清空</button>
        </div>
        <p v-if="historyWarning" class="muted" role="status">{{ historyWarning }}</p>
        <template v-if="kind === 'wms'">
          <button type="button" :disabled="!address.trim() || discoveringWms || busy" @click="discoverWms">{{ discoveringWms ? '正在读取…' : '读取服务图层' }}</button>
          <label v-if="currentWms">WMS 图层
            <select v-model="sourceLayer">
              <option v-for="layer in currentWms.layers" :key="layer.name" :value="layer.name">{{ layer.title }}</option>
            </select>
          </label>
        </template>
        <label v-if="kind === 'geotiff' || kind === 'vector'">源坐标系
          <select v-model="sourceCrs">
            <option value="">自动读取</option>
            <option value="EPSG:4326">WGS 84</option>
            <option value="EPSG:3857">Web 墨卡托</option>
          </select>
        </label>
        <label v-if="kind === 'geotiff'" class="layer">
          <input v-model="useLastBandAsAlpha" type="checkbox">
          将末波段用作透明度
        </label>
        <label v-if="local && (kind === 'xyz' || kind === 'mvt')">瓦片路径模板
          <input v-model="fileTemplate" :placeholder="kind === 'mvt' ? '{z}/{x}/{y}.pbf' : '{z}/{x}/{y}.png'">
        </label>
        <label v-if="kind === 'mvt'">内部图层名
          <input v-model="sourceLayer" :required="!local" :placeholder="local ? '留空读取 metadata.json' : '例如 roads'">
        </label>
        <label v-if="kind === 'osgb'" class="layer">
          <input v-model="osgbUnlit" type="checkbox">
          关闭预览光照
        </label>
        <button class="primary" type="submit" :disabled="busy || picking || (kind === 'wms' && (!selectedWmsLayer || discoveringWms))">{{ busy ? '正在加载…' : kind === 'osgb' ? '打开 OSGB 预览' : '添加图层' }}</button>
        <p v-if="error" class="error" role="alert">{{ error }}</p>
      </form>
      <section class="layers">
        <h2>图层 <span>{{ layers.length }}</span></h2>
        <p v-if="!layers.length" class="muted">添加数据源后，图层会显示在这里。</p>
        <ul>
          <li v-for="(layer, index) in layers" :key="layer.id" class="layer-row" :class="{ 'current-model': mode === 'model' && activeModelId === layer.id }">
            <div class="layer-summary">
              <input type="checkbox" :checked="layer.visible" :aria-label="'显示 ' + layer.label" @change="toggleLayer(layer)">
              <button type="button" class="layer-title" :title="'查看 ' + layer.label + ' 的来源'" @click="viewDetails(layer)">
                {{ layer.label }}<small>{{ layerFormat(layer) }} · {{ renderWindowLabels[layer.renderWindow] }}</small>
              </button>
              <button aria-label="移除图层" title="移除图层" class="icon-button" @click="removeLayer(layer)">×</button>
            </div>
            <div class="layer-actions">
              <button v-if="layer.tileInspector" type="button" :aria-pressed="nodeLayer === layer" @click="changeView('3d').then(() => toggleNodes(layer))">节点</button>
              <button v-if="layer.tileset" @click="changeView('3d').then(() => scene?.zoomTo(layer.tileset!))">定位</button>
              <button v-else-if="layer.bounds" @click="locateBoundedLayer(layer)">定位</button>
              <button v-else-if="layer.kind === 'model'" @click="selectModel(layer)">预览</button>
              <button v-else-if="layer.terrain" @click="changeView('3d')">三维场景</button>
              <button v-if="(mapLayerIds(layer).length || layer.imagery) && index > 0" aria-label="上移图层" title="上移图层" @click="moveLayerUp(index)">↑</button>
              <button @click="viewDetails(layer)">详情</button>
            </div>
            <p v-if="layer.tileFailure" class="error" role="status">部分瓦片加载异常。{{ layer.tileFailure }}</p>
          </li>
        </ul>
      </section>
    </aside>
    <div class="viewport" aria-label="地图画布">
      <div v-show="mode === '2d'" ref="mapElement" class="canvas"></div>
      <div v-show="mode === '3d'" ref="sceneElement" class="canvas"></div>
      <button v-if="mode === '3d' && !sceneError && layers.some(layer => layer.tileInspector)" type="button" class="node-panel-toggle" :aria-expanded="!!nodePanel" @click="toggleNodes()">节点树</button>
      <TileInspector v-if="mode === '3d' && nodePanel && !sceneError" :key="nodeLayer?.id" v-bind="nodePanel" @close="toggleNodes()" />
      <div v-if="mode === '3d' && sceneError" class="map-empty scene-recovery">
        <p class="error" role="alert">{{ sceneError }}</p>
        <button type="button" :disabled="busy" @click="restoreScene">以较低细节重新加载三维场景</button>
      </div>
      <ModelView v-if="mode === 'model' && activeModel?.resourceUrl" :url="activeModel.resourceUrl" :label="activeModel.label" :visible="activeModel.visible" />
      <div v-if="mode === 'osg'" class="map-empty scene-recovery">
        <strong>{{ lastOsg ? 'OSGB 在独立窗口中预览' : '打开 OSGB 工程开始预览' }}</strong>
        <small>{{ lastOsg ? '在左侧可选择另一个工程' : '在左侧选择 OSGB 工程目录' }}</small>
        <button v-if="lastOsg" type="button" :disabled="busy" @click="reopenOsg">重新打开独立窗口</button>
      </div>
      <div v-if="mode === '2d' && selectedBasemap === 'none' && !layers.some(layer => mapLayerIds(layer).length)" class="map-empty">
        <strong>添加图层以开始预览</strong>
        <small>{{ desktop ? '可将文件或瓦片目录拖入窗口' : '在左侧输入服务地址' }}</small>
      </div>
      <div v-if="dragging" class="drop-overlay">松开鼠标以填写数据来源</div>
    </div>
  </main>
  <footer><span>{{ mode === '2d' ? 'Web 墨卡托 · EPSG:3857' : mode === '3d' ? 'WGS 84 · 三维地球' : mode === 'model' ? '独立模型 · 局部坐标' : 'OSG 独立窗口 · 局部坐标' }}</span><span v-if="mode === '2d'">{{ pointer }}</span></footer>
  <dialog ref="detailDialog" class="source-detail" aria-labelledby="detail-title">
    <template v-if="detail">
      <div class="dialog-heading">
        <div><h2 id="detail-title">图层详情</h2><p>{{ detail.label }}</p></div>
        <form method="dialog"><button type="submit" aria-label="关闭详情">×</button></form>
      </div>
      <dl>
        <dt>数据类型</dt><dd>{{ layerFormat(detail) }}</dd>
        <dt>渲染窗口</dt><dd>{{ renderWindowLabels[detail.renderWindow] }}</dd>
        <template v-if="detail.internalName"><dt>源图层</dt><dd>{{ detail.internalName }}</dd></template>
        <template v-if="detail.fileTemplate"><dt>瓦片模板</dt><dd>{{ detail.fileTemplate }}</dd></template>
        <template v-if="detail.sourceCrs"><dt>指定坐标系</dt><dd>{{ detail.sourceCrs }}</dd></template>
        <template v-if="detail.bounds"><dt>经纬度范围</dt><dd>{{ detail.bounds.map(coordinate => coordinate.toFixed(5)).join('，') }}</dd></template>
      </dl>
      <label for="layer-address">{{ detail.local ? (isFileKind(detail.kind) ? '文件路径' : '目录路径') : '服务 URL' }}</label>
      <textarea id="layer-address" ref="detailAddress" :value="detail.address" rows="3" readonly></textarea>
      <button type="button" @click="copyAddress">复制地址</button>
      <span class="copy-status" role="status">{{ copyStatus }}</span>
    </template>
  </dialog>
</template>

