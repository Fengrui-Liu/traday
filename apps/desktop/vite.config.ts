import { defineConfig } from "vite"
import react from "@vitejs/plugin-react"

export default defineConfig({
  plugins: [react()],
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  build: {
    target: "safari18",
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes("\0")) return
          const marker = "node_modules/"
          const idx = id.lastIndexOf(marker)
          if (idx === -1) return
          const pkg = id.slice(idx + marker.length)
          if (/^(react|react-dom|scheduler)\//.test(pkg)) return "react-vendor"
          if (/^(us-atlas|world-atlas|topojson-client)\//.test(pkg)) return "openui-geo-data"
          if (/^katex\//.test(pkg)) return "katex"
          if (/^zod\//.test(pkg)) return "zod"
          return "vendor"
        },
      },
    },
  },
  clearScreen: false,
})
