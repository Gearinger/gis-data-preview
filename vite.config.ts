import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import { viteStaticCopy } from 'vite-plugin-static-copy'

export default defineConfig({
  plugins: [vue(), viteStaticCopy({ targets: [...['Assets', 'Workers', 'ThirdParty', 'Widgets'].map(directory => ({
    src: 'node_modules/cesium/Build/Cesium/' + directory,
    dest: 'cesium',
  })), {
    src: 'node_modules/three/examples/jsm/libs/draco/gltf/*',
    dest: 'model-decoders/draco',
  }] })],
  define: { CESIUM_BASE_URL: JSON.stringify('/cesium/') },
  server: { host: '127.0.0.1', port: 1420, strictPort: true },
})
