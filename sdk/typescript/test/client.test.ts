import assert from 'node:assert/strict'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { film, FrameCraft, keys, layer, scene } from '../src/index.js'

test('writes, looks at and renders a film', async () => {
  const d = await mkdtemp(join(tmpdir(), 'framecraft-'))
  const fc = await FrameCraft.local(d, { bin: process.env.VIDEO ?? 'video' })
  try {
    await fc.newProject({ project: 'a' })
    const content = film({ title: 'Hi', output: { width: 320, height: 180, fps: 24 }, scenes: [scene('one', { duration: 1, layers: [layer('text', 't', { text: 'Hello', size: 60, y: keys([0, 200], [0.5, 90, 'outCubic']) })] })] })
    await fc.writeProject({ project: 'a', content })
    assert.equal((await fc.frame('a', 0.6, 160))[1], 0x50)
    const r = await fc.render({ project: 'a', format: 'mp4' })
    assert.equal(r.frames, 24)
    await assert.rejects(fc.catalog({ kind: 'nope' }), /unknown list/)
  } finally { fc.close(); await rm(d, { recursive: true }) }
})
