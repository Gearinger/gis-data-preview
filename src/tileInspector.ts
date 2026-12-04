import {
  Cartesian3, HeadingPitchRange, HeadingPitchRoll, Math as CesiumMath, Matrix4,
  Quaternion, TranslationRotationScale, type Cesium3DTile, type Cesium3DTileset, type Viewer,
} from 'cesium'

export type Axis = 'x' | 'y' | 'z' | 'rx' | 'ry' | 'rz' | 'scale'
export type TileTransform = Record<Axis, number>
export const defaultTileTransform = (): TileTransform => ({ x: 0, y: 0, z: 0, rx: 0, ry: 0, rz: 0, scale: 1 })

export function composeTileTransform(original: Matrix4, value: TileTransform) {
  const rotation = Quaternion.fromHeadingPitchRoll(new HeadingPitchRoll(
    -CesiumMath.toRadians(value.rz), -CesiumMath.toRadians(value.ry), CesiumMath.toRadians(value.rx),
  ))
  const edit = Matrix4.fromTranslationRotationScale(new TranslationRotationScale(
    new Cartesian3(value.x, value.y, value.z), rotation, new Cartesian3(value.scale, value.scale, value.scale),
  ))
  return Matrix4.multiply(original, edit, new Matrix4())
}

type DrawTile = Cesium3DTile & {
  update: (...args: unknown[]) => void
  _commandsLength: number
  _contentHeader?: { uri?: string; url?: string }
}

export type TileEdits = {
  hidden: Set<string>
  transforms: Map<string, TileTransform>
}
export function createTileEdits(): TileEdits {
  return { hidden: new Set(), transforms: new Map() }
}

export function inspectTileset(viewer: Viewer, tileset: Cesium3DTileset, edits: TileEdits) {
  let frame = new WeakSet<Cesium3DTile>()
  let rendered = frame
  const paths = new WeakMap<Cesium3DTile, string>([[tileset.root, '0']])
  const originals = new WeakMap<Cesium3DTile, Matrix4>()
  const applied = new WeakMap<Cesium3DTile, TileTransform>()
  const patched = new WeakSet<Cesium3DTile>()

  function key(tile: Cesium3DTile): string {
    const cached = paths.get(tile)
    if (cached) return cached
    const path = tile.parent ? key(tile.parent) + '/' + tile.parent.children.indexOf(tile) : '0'
    paths.set(tile, path)
    return path
  }

  function hidden(path: string) {
    for (let current = path; current; current = current.includes('/') ? current.slice(0, current.lastIndexOf('/')) : '') {
      if (edits.hidden.has(current)) return true
    }
    return false
  }

  function apply(tile: Cesium3DTile, path: string) {
    const value = edits.transforms.get(path)
    if (value && applied.get(tile) !== value) {
      const original = originals.get(tile) ?? Matrix4.clone(tile.transform)
      originals.set(tile, original)
      tile.transform = composeTileTransform(original, value)
      applied.set(tile, value)
    } else if (!value && applied.has(tile)) {
      const original = originals.get(tile)!
      tile.transform = Matrix4.clone(original)
      applied.delete(tile)
    }
  }

  function suppressWhenHidden(tile: Cesium3DTile, path: string) {
    if (patched.has(tile)) return
    const internal = tile as DrawTile
    const update = internal.update
    // Cesium has no per-tile show flag. Suppress draw and pick updates
    // while leaving traversal and content processing intact.
    internal.update = function (...args) {
      if (hidden(path)) {
        this._commandsLength = 0
        return
      }
      update.apply(this, args)
    }
    patched.add(tile)
  }

  function find(path: string) {
    let tile: Cesium3DTile | undefined = tileset.root
    for (const index of path.split('/').slice(1)) tile = tile?.children[Number(index)]
    return tile
  }

  function refreshEdits() {
    for (const path of edits.transforms.keys()) {
      const tile = find(path)
      if (tile) apply(tile, path)
    }
  }

  const before = viewer.scene.preRender.addEventListener(() => {
    frame = new WeakSet()
    refreshEdits()
  })
  const visible = tileset.tileVisible.addEventListener((tile: Cesium3DTile) => {
    const path = key(tile)
    if (hidden(path)) suppressWhenHidden(tile, path)
    else frame.add(tile)
  })
  const after = viewer.scene.postRender.addEventListener(() => { rendered = frame })
  refreshEdits()

  return {
    root: tileset.root,
    find,
    key,
    hidden,
    rendered: (tile: Cesium3DTile) => tileset.show && rendered.has(tile) && !hidden(key(tile)),
    name(tile: Cesium3DTile) {
      const header = (tile as DrawTile)._contentHeader
      return (header?.uri ?? header?.url)?.split(/[?#]/)[0].split('/').at(-1)
        || (tile === tileset.root ? '根节点' : '节点 ' + key(tile))
    },
    setVisible(tile: Cesium3DTile, show: boolean) {
      const path = key(tile)
      if (show) {
        // Re-enable ancestors as well, so a selected descendant can become visible.
        for (let current = path; current; current = current.includes('/') ? current.slice(0, current.lastIndexOf('/')) : '') edits.hidden.delete(current)
      } else {
        edits.hidden.add(path)
        const pending = [tile]
        while (pending.length) {
          const descendant = pending.pop()!
          suppressWhenHidden(descendant, key(descendant))
          for (const child of descendant.children) pending.push(child)
        }
      }
      viewer.scene.requestRender()
    },
    setTransform(tile: Cesium3DTile, value?: TileTransform) {
      const path = key(tile)
      if (value) edits.transforms.set(path, { ...value })
      else edits.transforms.delete(path)
      apply(tile, path)
      viewer.scene.requestRender()
    },
    locate(tile: Cesium3DTile) {
      viewer.camera.flyToBoundingSphere(tile.boundingSphere, { duration: 0.65, offset: new HeadingPitchRange(0, -0.65, 0) })
    },
    destroy() {
      before()
      visible()
      after()
    },
  }
}

export type TileInspector = ReturnType<typeof inspectTileset>
