import assert from 'node:assert/strict'
import { test } from 'node:test'
import { Cartesian3, Event, Matrix4 } from 'cesium'
import { composeTileTransform, createTileEdits, defaultTileTransform, inspectTileset } from '../src/tileInspector.ts'

test('tile transforms use the original local matrix and preserve it when reset', () => {
  const original = Matrix4.fromTranslation(new Cartesian3(100, 200, 300))
  const result = composeTileTransform(original, { ...defaultTileTransform(), x: 5, ry: 90, scale: 2 })
  const origin = Matrix4.multiplyByPoint(result, Cartesian3.ZERO, new Cartesian3())
  const axis = Matrix4.multiplyByPoint(result, Cartesian3.UNIT_Z, new Cartesian3())
  assert.deepEqual(origin, new Cartesian3(105, 200, 300))
  assert.ok(Cartesian3.equalsEpsilon(axis, new Cartesian3(107, 200, 300), 1e-12))
  assert.deepEqual(Matrix4.getTranslation(original, new Cartesian3()), new Cartesian3(100, 200, 300))
})

test('hiding a branch suppresses its descendant draws and new children honor the override', () => {
  const tile = parent => ({
    parent, children: [], transform: Matrix4.clone(Matrix4.IDENTITY),
    update() { this.draws = (this.draws ?? 0) + 1 },
  })
  const root = tile()
  const branch = tile(root)
  const leaf = tile(branch)
  branch.children.push(leaf)
  root.children.push(branch)
  const tileset = { root, show: true, tileVisible: new Event() }
  const scene = { preRender: new Event(), postRender: new Event(), requestRender() {} }
  const inspector = inspectTileset({ scene }, tileset, createTileEdits())
  scene.preRender.raiseEvent()
  tileset.tileVisible.raiseEvent(leaf)
  scene.postRender.raiseEvent()
  assert.equal(inspector.rendered(leaf), true)
  inspector.setVisible(branch, false)
  leaf.update()
  assert.equal(leaf.draws, undefined)

  const lateLeaf = tile(branch)
  branch.children.push(lateLeaf)
  scene.preRender.raiseEvent()
  tileset.tileVisible.raiseEvent(lateLeaf)
  scene.postRender.raiseEvent()
  lateLeaf.update()
  assert.equal(lateLeaf.draws, undefined)
  assert.equal(inspector.rendered(lateLeaf), false)

  inspector.setVisible(lateLeaf, true)
  lateLeaf.update()
  assert.equal(lateLeaf.draws, 1)
  inspector.setTransform(leaf, { ...defaultTileTransform(), x: 10 })
  assert.equal(Matrix4.getTranslation(leaf.transform, new Cartesian3()).x, 10)
  inspector.setTransform(leaf)
  assert.equal(Matrix4.equals(leaf.transform, Matrix4.IDENTITY), true)
  inspector.destroy()
  assert.equal(tileset.tileVisible.numberOfListeners, 0)
})
