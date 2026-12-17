import { test } from 'node:test'
import assert from 'node:assert/strict'
import { cloudExpression } from '../ui/cloud-expression.js'
const view = { turn: 'real-turn' }
test('only typed activity in an active watched turn selects a moving face', () => {
  assert.equal(cloudExpression('work', 'model', view), 'thinking')
  assert.equal(cloudExpression('work', 'checking', view), 'checking')
  for (const a of ['response', 'browser', 'run', 'tool', 'edit', '', 'I am checking the tests'])
    assert.equal(cloudExpression('work', a, view), 'idle')
})
test('submitting, pending decisions, Stop, loss of stream, and reattach are not work expressions', () => {
  for (const v of [null, {}, { ...view, queued: true }, { ...view, watchPending: true },
    { ...view, stopRequested: true }, { ...view, avatarPausing: true }]) {
    assert.equal(cloudExpression('work', 'model', v), 'idle')
    assert.equal(cloudExpression('work', 'checking', v), 'idle')
  }
  for (const p of ['decision', 'attention', 'stopped', '']) {
    assert.equal(cloudExpression(p, 'checking', view), 'idle')
  }
})
test('a relief pose (no motion) requires persisted successful completion', () => {
  const t = { outcome: 'completed' }
  assert.equal(cloudExpression('done', 'model', null, t), 'relief')
  assert.equal(cloudExpression('done', 'model', view, t), 'idle')
  for (const bad of [{ ...t, error: 'network' }, { ...t, disconnected: true }, { outcome: 'failed' }, { ...t, steps: [{ state: 'error' }] },
    { ...t, steps: [{ blocked: true }] }, { ...t, steps: [{ state: 'declined' }] }, {}, null])
    assert.equal(cloudExpression('done', 'model', null, bad), 'idle')
})
