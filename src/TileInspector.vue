<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Cartesian2, type Cesium3DTile, type Viewer } from 'cesium'
import { defaultTileTransform, type Axis, type TileEdits, type TileInspector, type TileTransform } from './tileInspector'

const props = defineProps<{ controller: TileInspector; edits: TileEdits; viewer: Viewer }>()
const emit = defineEmits<{ close: [] }>()
const expanded = ref(new Set(['0']))
const chosenKey = ref('0')
const values = ref(defaultTileTransform())
const revision = ref(0)
const chosen = computed(() => {
  void revision.value
  return props.controller.find(chosenKey.value)
})
const limit = ref(300)
const operation = ref<'move' | 'rotate' | 'scale'>('move')
const mapEdit = ref(false)
const axes: { key: Axis; label: string; step: number; span: number; center: number }[] = [
  { key: 'x', label: 'X 平移（米）', step: 0.1, span: 100, center: 0 },
  { key: 'y', label: 'Y 平移（米）', step: 0.1, span: 100, center: 0 },
  { key: 'z', label: 'Z 平移（米）', step: 0.1, span: 100, center: 0 },
  { key: 'rx', label: 'X 旋转（°）', step: 1, span: 180, center: 0 },
  { key: 'ry', label: 'Y 旋转（°）', step: 1, span: 180, center: 0 },
  { key: 'rz', label: 'Z 旋转（°）', step: 1, span: 180, center: 0 },
  { key: 'scale', label: '等比缩放', step: 0.01, span: 4, center: 1 },
]
const rows = computed(() => {
  void revision.value
  const result: { tile: Cesium3DTile; key: string; depth: number; children: boolean; visible: boolean; rendered: boolean }[] = []
  const queue = [{ tile: props.controller.root, depth: 0 }]
  while (queue.length && result.length <= limit.value) {
    const { tile, depth } = queue.pop()!
    const key = props.controller.key(tile)
    const children = tile.children
    result.push({ tile, key, depth, children: !!children.length, visible: !props.controller.hidden(key), rendered: props.controller.rendered(tile) })
    if (expanded.value.has(key)) {
      for (let i = children.length - 1; i >= 0; i--) queue.push({ tile: children[i], depth: depth + 1 })
    }
  }
  return result
})

function expand(key: string) {
  if (expanded.value.has(key)) expanded.value.delete(key)
  else expanded.value.add(key)
}

function select(tile: Cesium3DTile) {
  chosenKey.value = props.controller.key(tile)
  values.value = { ...(props.edits.transforms.get(chosenKey.value) ?? defaultTileTransform()) }
}

function apply(next: TileTransform) {
  if (!chosen.value) return
  values.value = { ...next, scale: Math.max(0.01, next.scale) }
  props.controller.setTransform(chosen.value, values.value)
}

function input(axis: Axis, event: Event) {
  const value = (event.target as HTMLInputElement).valueAsNumber
  if (Number.isFinite(value)) apply({ ...values.value, [axis]: value })
}

function reset() {
  if (!chosen.value) return
  props.controller.setTransform(chosen.value)
  values.value = defaultTileTransform()
}

let timer: ReturnType<typeof setInterval>
let drag: { pointerId: number; x: number; y: number; value: TileTransform; inputs: boolean } | undefined
const canvas = props.viewer.canvas
const originalTabIndex = canvas.getAttribute('tabindex')

function finish() {
  if (!drag) return
  const { pointerId, inputs } = drag
  drag = undefined
  if (canvas.hasPointerCapture(pointerId)) canvas.releasePointerCapture(pointerId)
  if (!props.viewer.isDestroyed()) props.viewer.scene.screenSpaceCameraController.enableInputs = inputs
}

function start(event: PointerEvent) {
  if (!mapEdit.value || !chosen.value || event.button !== 0 || drag) return
  event.preventDefault()
  event.stopImmediatePropagation()
  canvas.focus({ preventScroll: true })
  if (event.altKey) {
    const rect = canvas.getBoundingClientRect()
    const hit = props.viewer.scene.pick(new Cartesian2(event.clientX - rect.left, event.clientY - rect.top))
    const tile = hit?.content?.tile as Cesium3DTile | undefined
    if (tile?.tileset === props.controller.root.tileset) {
      for (let ancestor = tile.parent; ancestor; ancestor = ancestor.parent) expanded.value.add(props.controller.key(ancestor))
      select(tile)
    }
    return
  }
  const camera = props.viewer.scene.screenSpaceCameraController
  drag = { pointerId: event.pointerId, x: event.clientX, y: event.clientY, value: { ...values.value }, inputs: camera.enableInputs }
  camera.enableInputs = false
  canvas.setPointerCapture(event.pointerId)
}

function nudge(base: TileTransform, dx: number, dy: number, vertical: boolean) {
  if (operation.value === 'scale') apply({ ...base, scale: base.scale * Math.exp(Math.max(-10, Math.min(10, -dy / 200))) })
  else if (operation.value === 'rotate') apply(vertical
    ? { ...base, ry: base.ry + dx / 2, rx: base.rx - dy / 2 }
    : { ...base, rz: base.rz + (dx - dy) / 2 })
  else apply(vertical ? { ...base, z: base.z - dy / 4 } : { ...base, x: base.x + dx / 4, y: base.y - dy / 4 })
}

function move(event: PointerEvent) {
  if (drag?.pointerId !== event.pointerId) return
  event.preventDefault()
  event.stopImmediatePropagation()
  nudge(drag.value, event.clientX - drag.x, event.clientY - drag.y, event.shiftKey)
}

function end(event: PointerEvent) {
  if (drag?.pointerId === event.pointerId) finish()
}

function keyboard(event: KeyboardEvent) {
  if (!mapEdit.value) return
  if (event.key === 'Escape') { mapEdit.value = false; return }
  const dx = event.key === 'ArrowRight' ? 4 : event.key === 'ArrowLeft' ? -4 : 0
  const dy = event.key === 'ArrowDown' ? 4 : event.key === 'ArrowUp' ? -4 : 0
  if (!dx && !dy) return
  event.preventDefault()
  event.stopImmediatePropagation()
  nudge(values.value, dx, dy || (operation.value === 'scale' ? -dx : 0), event.shiftKey)
}

watch(mapEdit, enabled => { if (!enabled) finish() })
onMounted(() => {
  if (originalTabIndex === null) canvas.tabIndex = 0
  select(props.controller.root)
  timer = setInterval(() => { revision.value++ }, 250)
  canvas.addEventListener('pointerdown', start, true)
  canvas.addEventListener('pointermove', move, true)
  canvas.addEventListener('pointerup', end, true)
  canvas.addEventListener('pointercancel', end, true)
  canvas.addEventListener('lostpointercapture', end, true)
  canvas.addEventListener('keydown', keyboard, true)
})
onBeforeUnmount(() => {
  clearInterval(timer)
  finish()
  if (originalTabIndex === null) canvas.removeAttribute('tabindex')
  canvas.removeEventListener('pointerdown', start, true)
  canvas.removeEventListener('pointermove', move, true)
  canvas.removeEventListener('pointerup', end, true)
  canvas.removeEventListener('pointercancel', end, true)
  canvas.removeEventListener('lostpointercapture', end, true)
  canvas.removeEventListener('keydown', keyboard, true)
})
</script>

<template>
  <section class="tile-inspector" aria-label="3D Tiles 节点">
    <div class="tile-inspector-heading">
      <h2>3D Tiles 节点</h2>
      <button type="button" aria-label="关闭节点面板" @click="emit('close')">关闭</button>
    </div>
    <ul class="tile-tree" aria-label="节点树">
      <li v-for="row in rows.slice(0, limit)" :key="row.key" :style="{ paddingInlineStart: Math.min(row.depth, 12) * 12 + 'px' }">
        <button v-if="row.children" type="button" class="tile-expand" :aria-expanded="expanded.has(row.key)" :aria-label="'展开或折叠 ' + controller.name(row.tile)" @click="expand(row.key)">{{ expanded.has(row.key) ? '−' : '+' }}</button>
        <span v-else class="tile-expand"></span>
        <input type="checkbox" :checked="row.visible" :aria-label="'显示 ' + controller.name(row.tile)" @change="controller.setVisible(row.tile, ($event.target as HTMLInputElement).checked); revision++">
        <button type="button" class="tile-node" :aria-pressed="chosen === row.tile" :title="controller.name(row.tile)" @click="select(row.tile)">{{ controller.name(row.tile) }}</button>
        <small :class="{ 'tile-rendered': row.rendered }">{{ !row.visible ? '已隐藏' : row.rendered ? '已渲染' : '未渲染' }}</small>
      </li>
      <li v-if="rows.length > limit"><button type="button" @click="limit += 300">显示更多节点</button></li>
    </ul>
    <div v-if="chosen" class="tile-transform">
      <div class="tile-inspector-heading">
        <h2>节点变换</h2>
        <button type="button" @click="controller.locate(chosen)">定位</button>
        <button type="button" @click="reset">重置</button>
      </div>
      <div v-for="axis in axes" :key="axis.key" class="tile-transform-axis">
        <label :for="'tile-transform-' + axis.key">{{ axis.label }}</label>
        <input :id="'tile-transform-' + axis.key" type="number" :value="values[axis.key]" :min="axis.key === 'scale' ? 0.01 : undefined" :step="axis.step" @input="input(axis.key, $event)">
        <input type="range" :aria-label="axis.label + '滑块'" :value="values[axis.key]" :min="axis.key === 'scale' ? 0.01 : Math.min(axis.center - axis.span, values[axis.key])" :max="Math.max(axis.center + axis.span, values[axis.key])" :step="axis.step" @input="input(axis.key, $event)">
      </div>
      <div class="tile-inspector-heading">
        <select v-model="operation" aria-label="地图操作">
          <option value="move">平移</option>
          <option value="rotate">旋转</option>
          <option value="scale">缩放</option>
        </select>
        <button type="button" :aria-pressed="mapEdit" @click="mapEdit = !mapEdit; if (mapEdit) canvas.focus()">{{ mapEdit ? '退出地图编辑' : '在地图上编辑' }}</button>
      </div>
      <small v-if="mapEdit">拖动或按方向键调整。Alt + 单击选择地图上的节点，Shift 切换轴，Esc 退出。</small>
    </div>
  </section>
</template>
