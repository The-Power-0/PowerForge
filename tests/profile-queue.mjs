import assert from 'node:assert/strict'
import test from 'node:test'
import { createProfileQueue } from '../src/lib/profileQueue.ts'

test('first click dispatches immediately and only the latest of each kind follows', async () => {
  const queue = createProfileQueue()
  const seen = []
  const gate = Promise.withResolvers()
  queue.submit('fan', async () => { seen.push('auto'); await gate.promise })
  assert.deepEqual(seen, ['auto'])
  for (let i = 0; i < 1000; i++) {
    queue.submit('fan', async () => { seen.push(i) })
    queue.submit('power', async () => { seen.push('obsolete') })
  }
  queue.submit('power', async () => { seen.push('turbo') })
  assert.deepEqual(seen, ['auto'])
  gate.resolve()
  await new Promise(resolve => setImmediate(resolve))
  assert.deepEqual(seen, ['auto', 999, 'turbo'])
  assert.equal(queue.hasPending(), false)
})

test('cancel a pending slider change without dropping the fan request', async () => {
  const queue = createProfileQueue()
  const seen = []
  queue.submit('power', async () => { seen.push('balanced') })
  queue.submit('power', async () => { seen.push('custom') })
  queue.submit('fan', async () => { seen.push('max') })
  queue.cancel('power')
  await new Promise(resolve => setImmediate(resolve))
  assert.deepEqual(seen, ['balanced', 'max'])
})
