import assert from 'node:assert/strict'
import { beforeEach, test } from 'node:test'
import { basemapInsertionPoint, basemaps, defaultBasemap, getBasemap } from '../src/basemaps.ts'
import { readHistory, rememberSource, writeHistory, historyLabel } from '../src/sourceHistory.ts'
import { resolveModelAsset, terrainBaseUrl } from '../src/sourceUrls.ts'
import { renderWindowsFor } from '../src/renderWindows.ts'
import { CesiumTerrainProvider, HeightmapTerrainData, Resource } from 'cesium'

const values = new Map()
Object.defineProperty(globalThis, 'localStorage', {
  value: { getItem: key => values.get(key) ?? null, setItem: (key, value) => values.set(key, value) },
})
beforeEach(() => values.clear())

test('imagery sources offer both maps while models and tiles use their supported windows', () => {
  for (const kind of ['xyz', 'geotiff', 'wms']) assert.deepEqual(renderWindowsFor(kind), ['2d', '3d'])
  assert.deepEqual(renderWindowsFor('vector'), ['2d'])
  assert.deepEqual(renderWindowsFor('mvt'), ['2d'])
  assert.deepEqual(renderWindowsFor('3dtiles'), ['3d'])
  assert.deepEqual(renderWindowsFor('terrain'), ['3d'])
  assert.deepEqual(renderWindowsFor('model'), ['model'])
  assert.deepEqual(renderWindowsFor('osgb'), ['osg'])
})

const recent = {
  address: 'https://maps.example/wms?token=example',
  fileTemplate: '', sourceLayer: 'roads', sourceCrs: '', useLastBandAsAlpha: false,
}

test('history persists separate groups, deduplicates, and masks URL queries in labels', () => {
  let history = rememberSource({}, 'wms:url', recent)
  history = rememberSource(history, 'wms:url', { ...recent, sourceLayer: 'buildings' })
  for (let index = 0; index < 25; index++) {
    history = rememberSource(history, 'vector:local', { ...recent, address: 'E:/vectors/' + index + '.shp' })
  }
  assert.equal(writeHistory(history), true)
  const restored = readHistory()
  assert.equal(restored['wms:url'].length, 1)
  assert.equal(restored['wms:url'][0].sourceLayer, 'buildings')
  assert.equal(restored['wms:url'][0].address, recent.address)
  assert.equal(restored['vector:local'].length, 20)
  assert.match(restored['vector:local'][0].address, /24\.shp$/)
  assert.equal(historyLabel(recent, false), 'https://maps.example/wms?…')
})

test('ignore malformed history and unknown source groups', () => {
  localStorage.setItem('gis-preview.recent-sources.v1', '{')
  assert.deepEqual(readHistory(), {})
  assert.ok(writeHistory({ 'model:local': [null, recent], 'unrecognized:local': [recent] }))
  assert.deepEqual(readHistory(), { 'model:local': [recent] })
})

test('online basemaps are opt-in, attributed, and placed behind user data', () => {
  assert.equal(getBasemap(defaultBasemap), undefined)
  assert.equal(basemapInsertionPoint(['background', 'builtin-basemap', 'roads', 'labels']), 'roads')
  assert.equal(basemapInsertionPoint(['background']), undefined)
  assert.equal(Object.keys(basemaps).length, 3)
  for (const preset of Object.values(basemaps)) {
    assert.match(preset.url, /^https:\/\//)
    assert.ok(['{x}', '{y}', '{z}'].every(segment => preset.url.includes(segment)))
    assert.match(preset.attribution, /href="https:\/\//)
  }
})

test('normalizes terrain paths while preserving authorization and local origins', () => {
  assert.equal(terrainBaseUrl('https://maps.example/terrain/LAYER.JSON?token=a#map').href,
    'https://maps.example/terrain/?token=a')
  assert.equal(terrainBaseUrl('http://gisdata.localhost/fixture').href, 'http://gisdata.localhost/fixture/')
  assert.equal(terrainBaseUrl('gisdata://localhost/local/layer.json').href, 'gisdata://localhost/local/')
})

test('Cesium fetches the terrain manifest and tile with the supplied token', async () => {
  const original = Resource._Implementations.loadWithXhr
  const requests = []
  const heights = new Uint8Array(65 * 65 * 2 + 2)
  try {
    Resource._Implementations.loadWithXhr = (url, type, method, body, headers, deferred) => {
      requests.push(url)
      if (new URL(url).pathname.endsWith('/layer.json')) {
        deferred.resolve(JSON.stringify({ tilejson: '2.1.0', version: '1.0.0', format: 'heightmap-1.0',
          scheme: 'tms', tiles: ['{z}/{x}/{y}.terrain'],
          available: [[{ startX: 0, startY: 0, endX: 1, endY: 0 }]] }))
      } else {
        deferred.resolve(heights.buffer)
      }
    }
    const resource = new Resource({ url: terrainBaseUrl('https://maps.example/terrain/layer.json?token=terrain').href })
    const provider = await CesiumTerrainProvider.fromUrl(resource)
    assert.ok(await provider.requestTileGeometry(0, 0, 0) instanceof HeightmapTerrainData)
    assert.deepEqual(requests, [
      'https://maps.example/terrain/layer.json?token=terrain',
      'https://maps.example/terrain/0/0/0.terrain?token=terrain',
    ])
  } finally {
    Resource._Implementations.loadWithXhr = original
  }
})

test('model companion files stay within their registered directory', () => {
  const base = 'http://gisdata.localhost/model-id/'
  assert.equal(resolveModelAsset('textures/fox.png', base), base + 'textures/fox.png')
  assert.equal(resolveModelAsset('blob:http://localhost/3', base), 'blob:http://localhost/3')
  assert.throws(() => resolveModelAsset('../private.png', base), /模型目录/)
  assert.throws(() => resolveModelAsset('%2e%2e/private.png', base), /模型目录/)
  assert.throws(() => resolveModelAsset('https://other.example/image.png', base), /模型目录/)
})

