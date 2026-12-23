import { build } from 'esbuild'
import { fileURLToPath } from 'node:url'

const directory = fileURLToPath(new URL('.', import.meta.url))
await build({
  absWorkingDir: directory,
  entryPoints: ['remanga.js'],
  outdir: process.argv[2] ?? '../../plugin-host/community-bundles',
  bundle: true,
  platform: 'node',
  target: 'node22',
  format: 'cjs',
})
