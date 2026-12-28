import { defineConfig } from 'vite';
import tailwindcss from '@tailwindcss/vite';

export default defineConfig({
  plugins: [tailwindcss()],
  clearScreen: false,
  server: {
    host: '127.0.0.1',
    watch: {
      ignored: ['**/src-tauri/**', '**/.cache/**', '**/releases/**', '**/.venv-standalone/**'],
    },
  },
  esbuild: {
    drop: ['debugger'],
  },
  build: {
    target: 'es2022',
    sourcemap: false,
    cssMinify: true,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (!id.includes('node_modules')) return;
          if (id.includes('konva') || id.includes('react-konva')) return 'vendor-konva';
          if (id.includes('lucide-react')) return 'vendor-icons';
          if (id.includes('@radix-ui')) return 'vendor-radix';
          if (id.includes('react-dom') || id.includes('react')) return 'vendor-react';
        },
      },
    },
  },
});
