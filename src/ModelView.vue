<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref, watch } from 'vue'
import * as THREE from 'three'
import { OrbitControls } from 'three/addons/controls/OrbitControls.js'
import { FBXLoader } from 'three/addons/loaders/FBXLoader.js'
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js'
import { DRACOLoader } from 'three/addons/loaders/DRACOLoader.js'
import { OBJLoader } from 'three/addons/loaders/OBJLoader.js'
import { MTLLoader } from 'three/addons/loaders/MTLLoader.js'
import { MeshoptDecoder } from 'three/addons/libs/meshopt_decoder.module.js'
import { resolveModelAsset } from './sourceUrls'

const props = defineProps<{ url: string; label: string; visible: boolean }>()
const host = ref<HTMLElement>()
const status = ref('')
const error = ref('')
const warning = ref('')
let renderer: THREE.WebGLRenderer | undefined
let controls: OrbitControls | undefined
let observer: ResizeObserver | undefined
let model: THREE.Object3D | undefined
let resize: (() => void) | undefined
let decoder: DRACOLoader | undefined
let fetchAbort: AbortController | undefined
let generation = 0
const scene = new THREE.Scene()
const camera = new THREE.PerspectiveCamera(42, 1, 0.01, 1000)
scene.background = new THREE.Color('#e3ece9')
scene.add(new THREE.HemisphereLight('#ffffff', '#8aa59b', 2.5))
const light = new THREE.DirectionalLight('#fffbef', 2.5)
light.position.set(4, 7, 3)
scene.add(light)
scene.add(new THREE.GridHelper(12, 24, '#8ca8a0', '#c3d4ce'))

function release(object: THREE.Object3D) {
  const materials = new Set<THREE.Material>()
  const textures = new Set<THREE.Texture>()
  object.traverse(child => {
    if (!(child instanceof THREE.Mesh) && !(child instanceof THREE.Line) && !(child instanceof THREE.Points)) return
    child.geometry.dispose()
    for (const material of Array.isArray(child.material) ? child.material : [child.material]) {
      materials.add(material)
      for (const value of Object.values(material)) if (value instanceof THREE.Texture) textures.add(value)
    }
    if (child instanceof THREE.SkinnedMesh) child.skeleton.dispose()
  })
  textures.forEach(texture => texture.dispose())
  materials.forEach(material => material.dispose())
}

function home() {
  camera.position.set(5, 3.5, 6)
  controls?.target.set(0, 1, 0)
  controls?.update()
}

async function load(url: string) {
  if (!renderer) return
  const current = ++generation
  fetchAbort?.abort()
  const abort = new AbortController()
  fetchAbort = abort
  if (model) {
    scene.remove(model)
    release(model)
    model = undefined
  }
  status.value = '正在读取模型…'
  error.value = ''
  warning.value = ''
  const base = new URL('.', url).href
  const extension = new URL(url).pathname.split('.').at(-1)?.toLowerCase()
  const manager = new THREE.LoadingManager()
  manager.setURLModifier(path => resolveModelAsset(path, base))
  try {
    const response = await fetch(url, { signal: abort.signal })
    if (!response.ok) throw new Error('无法读取模型文件。')
    let result: THREE.Object3D
    if (extension === 'glb') {
      decoder ??= new DRACOLoader().setDecoderPath('/model-decoders/draco/')
      result = (await new GLTFLoader(manager).setDRACOLoader(decoder).setMeshoptDecoder(MeshoptDecoder)
        .parseAsync(await response.arrayBuffer(), base)).scene
    } else if (extension === 'fbx') {
      result = new FBXLoader(manager).parse(await response.arrayBuffer(), base)
    } else {
      const contents = await response.text()
      const loader = new OBJLoader(manager)
      const library = contents.match(/^mtllib[ \t]+([^\r\n]+)$/m)?.[1]?.trim()
      if (library) {
        const mtl = new URL(resolveModelAsset(library, base))
        const resource = await fetch(mtl, { signal: abort.signal })
        if (resource.ok) loader.setMaterials(new MTLLoader(manager).parse(await resource.text(), new URL('.', mtl).href))
        else if (current === generation) warning.value = '材质文件不可用，已用默认材质显示几何。'
      }
      result = loader.parse(contents)
    }
    if (current !== generation) {
      release(result)
      return
    }
    const box = new THREE.Box3().setFromObject(result)
    const size = box.getSize(new THREE.Vector3())
    const extent = Math.max(size.x, size.y, size.z)
    if (!Number.isFinite(extent) || extent <= 0) {
      release(result)
      throw new Error('模型中没有可预览的几何。')
    }
    const center = box.getCenter(new THREE.Vector3())
    const scale = 4 / extent
    const group = new THREE.Group()
    group.add(result)
    group.scale.setScalar(scale)
    group.position.set(-center.x * scale, -box.min.y * scale, -center.z * scale)
    group.visible = props.visible
    model = group
    scene.add(group)
    home()
  } catch (cause) {
    if (current === generation) error.value = cause instanceof Error ? cause.message : String(cause)
  } finally {
    if (current === generation) status.value = ''
  }
}

onMounted(() => {
  try {
    renderer = new THREE.WebGLRenderer({ antialias: true })
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2))
    renderer.setClearColor('#e3ece9')
    host.value!.append(renderer.domElement)
    controls = new OrbitControls(camera, renderer.domElement)
    controls.enableDamping = true
    resize = () => {
      const width = host.value!.clientWidth
      const height = host.value!.clientHeight
      if (!width || !height) return
      camera.aspect = width / height
      camera.updateProjectionMatrix()
      renderer?.setSize(width, height)
    }
    observer = new ResizeObserver(resize)
    observer.observe(host.value!)
    resize()
    renderer.setAnimationLoop(() => {
      controls?.update()
      renderer?.render(scene, camera)
    })
    home()
    void load(props.url)
  } catch (cause) {
    error.value = '无法启动模型预览。' + String(cause)
  }
})

watch(() => props.url, load)
watch(() => props.visible, visible => { if (model) model.visible = visible })

onBeforeUnmount(() => {
  ++generation
  fetchAbort?.abort()
  observer?.disconnect()
  renderer?.setAnimationLoop(null)
  controls?.dispose()
  for (const child of scene.children) release(child)
  decoder?.dispose()
  renderer?.dispose()
})
</script>

<template>
  <div class="model-view">
    <div ref="host" class="canvas" aria-label="三维模型画布"></div>
    <div class="model-tools">
      <div><strong>{{ label }}</strong><small>独立模型视图</small></div>
      <button type="button" @click="home">重置视角</button>
    </div>
    <div v-if="status || error" class="map-notice" role="status">{{ error || status }}</div>
    <div v-if="warning" class="model-warning" role="status">{{ warning }}</div>
    <div class="model-hint">拖动旋转 · 滚轮缩放 · 右键平移</div>
  </div>
</template>

