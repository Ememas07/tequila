import assert from 'node:assert/strict'
import { test } from 'node:test'
import { UI_SCALE_CHOICES, UI_SCALE_DEFAULT, uiScaleOf } from '../src/ui-scale.js'

test('the launcher is at 100 % until a size is picked', () => {
  assert.equal(UI_SCALE_DEFAULT, '1')
  for (const saved of [null, undefined, '', '2', 'big']) assert.equal(uiScaleOf(saved), '1')
})

test('a picked size stays, Auto too', () => {
  assert.ok(UI_SCALE_CHOICES.some(([value]) => value === 'auto'))
  for (const [value] of UI_SCALE_CHOICES) assert.equal(uiScaleOf(value), value)
})
