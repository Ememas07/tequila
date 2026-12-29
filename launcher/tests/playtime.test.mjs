import assert from 'node:assert/strict'
import { test } from 'node:test'
import { formatPlaytime, formatSessionElapsed, livePlaytime } from '../src/playtime.js'

test('formatPlaytime handles zero, sub-minute, minutes, whole hours, and hours+minutes', () => {
  assert.equal(formatPlaytime(0), '0m')
  assert.equal(formatPlaytime(-5), '0m')
  assert.equal(formatPlaytime(1), '< 1m')
  assert.equal(formatPlaytime(59), '< 1m')
  assert.equal(formatPlaytime(60), '1m')
  assert.equal(formatPlaytime(42 * 60 + 40), '42m')
  assert.equal(formatPlaytime(3600), '1h')
  assert.equal(formatPlaytime(3600 + 5 * 60), '1h 5m')
  assert.equal(formatPlaytime(14 * 3600 + 59 * 60 + 59), '14h 59m')
})

test('formatSessionElapsed formats mm:ss and h:mm:ss', () => {
  assert.equal(formatSessionElapsed(0), '00:00')
  assert.equal(formatSessionElapsed(42), '00:42')
  assert.equal(formatSessionElapsed(12 * 60 + 5), '12:05')
  assert.equal(formatSessionElapsed(3600 + 4 * 60 + 18), '1:04:18')
})

test('livePlaytime advances smoothly from sessionStartedAtMs without double-counting', () => {
  const idle = livePlaytime(
    { totalSeconds: 500, sessions: 2, lastPlayedAt: 100, lastSessionSeconds: 200, activeSessionSeconds: null, sessionStartedAtMs: null },
    1_700_000_000_000,
  )
  assert.deepEqual(idle, { totalSeconds: 500, sessionSeconds: null })

  const active = livePlaytime(
    { totalSeconds: 530, sessions: 3, lastPlayedAt: 100, lastSessionSeconds: 30, activeSessionSeconds: 30, sessionStartedAtMs: 1_000_000 },
    1_045_000,
  )
  assert.deepEqual(active, { totalSeconds: 545, sessionSeconds: 45 })
})
