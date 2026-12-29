import assert from 'node:assert/strict'
import { test } from 'node:test'
import { autoResolution, resolutionAspect, resolutionForAspect } from '../src/controls.ts'

test('3840x1200 is 32:10, apart from 32:9 and 21:9', () => {
  assert.equal(resolutionAspect('3840x1200'), '32:10')
  assert.equal(resolutionAspect('3840x1080'), '32:9')
  assert.equal(resolutionAspect('5120x1440'), '32:9')
  assert.equal(resolutionAspect('3840x1600'), '21:9')
})

test('choosing 32:10 picks 3840x1200', () => {
  const sizes = ['5120x1440', '3840x1600', '3840x1200', '3840x1080', '2560x1440']
  const display = { displayWidth: 3840, displayHeight: 1200 }
  assert.equal(resolutionForAspect('32:10', '2560x1440', sizes, display), '3840x1200')
  assert.equal(resolutionForAspect('32:10', '3840x1200', sizes, display), '3840x1200')
})

// The same as `auto_draws_no_more_than_the_screen_shows` in src-tauri/src/hardware.rs.
test('Auto names the size the game starts at', () => {
  const auto = (console, displayWidth, displayHeight, ultrawide = false) =>
    autoResolution({ console, ultrawide }, { displayWidth, displayHeight })
  assert.equal(auto('series-x', 2560, 1440), '2560x1440')
  assert.equal(auto('series-x', 1920, 1080), '1920x1080')
  assert.equal(auto('series-x', 2560, 1600), '2560x1440')
  assert.equal(auto('series-x', 3440, 1440), '2560x1440')
  assert.equal(auto('series-x', 1600, 900), '1280x720')
  assert.equal(auto('series-x', 1024, 768), '1280x720')
  assert.equal(auto('series-x', 3840, 2160), '3840x2160')
  assert.equal(auto('series-x', 5120, 2880), '3840x2160')
  assert.equal(auto('series-s', 2560, 1440), '1920x1080')
  assert.equal(auto('series-x', 3440, 1440, true), '3440x1440')
  assert.equal(auto('series-s', 3440, 1440, true), '3440x1440')
})

test('Auto names no size while the screen is unknown', () => {
  assert.equal(autoResolution({ console: 'series-x', ultrawide: false }, undefined), undefined)
  assert.equal(autoResolution({ console: 'series-x', ultrawide: false }, { displayWidth: null, displayHeight: null }), undefined)
})
