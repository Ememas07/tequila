import assert from 'node:assert/strict'
import { test } from 'node:test'
import { shadersPrepared, warnAboutShaders } from '../src/shader-warning.js'

test('Classic warns once per version until the shaders are prepared', () => {
  assert.equal(warnAboutShaders('classic', '1.1.0', null), true)
  assert.equal(warnAboutShaders('classic', '1.1.0', '1.0.1'), true)
  assert.equal(warnAboutShaders('classic', '1.1.0', '1.1.0'), false)
})

test('Native prepares by itself, and an unknown version is no reason to warn', () => {
  assert.equal(warnAboutShaders('native', '1.1.0', null), false)
  assert.equal(warnAboutShaders('classic', '', null), false)
})

test('only a preparation that ran to its end counts', () => {
  assert.equal(shadersPrepared({ active: false, kind: 'shaders', message: 'Prepare Shaders finished' }), true)
  assert.equal(shadersPrepared({ active: true, kind: 'shaders', message: 'Preparing shaders' }), false)
  assert.equal(shadersPrepared({ active: false, kind: 'shaders', message: 'Prepare Shaders ended with exit code 1' }), false)
  assert.equal(shadersPrepared({ active: false, kind: 'play', message: 'Play finished' }), false)
  assert.equal(shadersPrepared(null), false)
})
