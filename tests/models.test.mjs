import assert from 'node:assert/strict'
import { test } from 'node:test'
import { Box3, Vector3 } from 'three'
import { FBXLoader } from 'three/addons/loaders/FBXLoader.js'
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js'
import { OBJLoader } from 'three/addons/loaders/OBJLoader.js'

function assertTriangle(model) {
  const size = new Box3().setFromObject(model).getSize(new Vector3())
  assert.deepEqual(size.toArray(), [1, 1, 0])
}

test('OBJ reads a triangle without a companion material file', () => {
  const model = new OBJLoader().parse('o Triangle\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n')
  assertTriangle(model)
})

test('GLB reads an embedded geometry buffer', async () => {
  const document = {
    asset: { version: '2.0' },
    scene: 0, scenes: [{ nodes: [0] }], nodes: [{ mesh: 0 }],
    meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
    buffers: [{ byteLength: 36 }], bufferViews: [{ buffer: 0, byteLength: 36, target: 34962 }],
    accessors: [{ bufferView: 0, componentType: 5126, count: 3, type: 'VEC3', min: [0, 0, 0], max: [1, 1, 0] }],
  }
  const raw = Buffer.from(JSON.stringify(document))
  const json = Buffer.alloc(Math.ceil(raw.length / 4) * 4, 0x20)
  raw.copy(json)
  const glb = new ArrayBuffer(12 + 8 + json.length + 8 + 36)
  const header = new DataView(glb)
  header.setUint32(0, 0x46546c67, true)
  header.setUint32(4, 2, true)
  header.setUint32(8, glb.byteLength, true)
  header.setUint32(12, json.length, true)
  header.setUint32(16, 0x4e4f534a, true)
  new Uint8Array(glb, 20, json.length).set(json)
  header.setUint32(20 + json.length, 36, true)
  header.setUint32(24 + json.length, 0x004e4942, true)
  new Float32Array(glb, 28 + json.length, 9).set([0, 0, 0, 1, 0, 0, 0, 1, 0])
  assertTriangle((await new GLTFLoader().parseAsync(glb, '')).scene)
})

test('FBX reads a local ASCII mesh', () => {
  const fbx = [
    '; FBX 7.4.0 project file',
    'FBXHeaderExtension:  {',
    '\tFBXVersion: 7400',
    '}',
    'Objects:  {',
    '\tGeometry: 1, "Geometry::Triangle", "Mesh" {',
    '\t\tVertices: *9 {',
    '\t\t\ta: 0,0,0,1,0,0,0,1,0',
    '\t\t}',
    '\t\tPolygonVertexIndex: *3 {',
    '\t\t\ta: 0,1,-3',
    '\t\t}',
    '\t}',
    '\tModel: 2, "Model::Triangle", "Mesh" {',
    '\t}',
    '}',
    'Connections:  {',
    '\tC: "OO",1,2',
    '}',
  ].join('\n')
  const model = new FBXLoader().parse(new TextEncoder().encode(fbx).buffer, '')
  assertTriangle(model)
})

