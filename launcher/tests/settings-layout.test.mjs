import assert from 'node:assert/strict'
import fs from 'node:fs'
import { test } from 'node:test'
import { dualsenseFields, gameTabLaunchFields, launchFields, settingsTabs, soundTabFields } from '../src/controls.ts'
import { externalFields, externalUsed } from '../src/external-settings.ts'
import { foldSection, sectionKeys, settingsLayout, tabKeys } from '../src/settings-layout.js'

const homes = [...Object.keys(settingsLayout).flatMap(tabKeys), ...soundTabFields, ...gameTabLaunchFields, ...dualsenseFields]

test('every setting has one home', () => {
  assert.deepEqual(homes.filter((key, at) => homes.indexOf(key) !== at), [])
  const tabs = new Set(settingsTabs.map(tab => tab.id))
  assert.deepEqual(Object.keys(settingsLayout).filter(id => !tabs.has(id)), [])
})

test('no launch option lost its place', () => {
  // The trophies have a page of their own; these two are drawn by the Controls tab itself.
  const elsewhere = ['trophies', 'trophySize', 'trophyPlace', 'trophyVolume', 'keyboardMouse', 'padMenu']
  assert.deepEqual(launchFields.map(f => f.key).filter(key => !homes.includes(key)).sort(), elsewhere.sort())
})

test('no row of settings.ini lost its place', () => {
  // (The launcher's own rows, and the title's, which settings.rs takes from Classic's source.)
  const rust = ['../src-tauri/src/settings.rs', '../../crates/larp-game/src/settings.rs']
    .map(file => fs.readFileSync(new URL(file, import.meta.url), 'utf8')).join('\n')
  const known = key => rust.includes(`"${key}"`)
  for (const key of ['fsr_version', 'cutscene_gate', 'menu_key', 'panel_corner', 'darkening_strength']) assert.ok(homes.includes(key) && known(key), key)
  const launch = new Set([...launchFields.map(f => f.key), 'aspectRatio', 'fgMaker', 'shaderReplace', 'fastStreamDir', 'fastStreamCache'])
  assert.deepEqual(Object.keys(settingsLayout).flatMap(tabKeys).filter(key => !launch.has(key) && !known(key)), [])
})

test('what a choice makes useless is folded away, never left out', () => {
  for (const section of Object.values(settingsLayout).flat()) {
    const { shown, more, idle } = foldSection(section, key => key.length % 2 === 0)
    assert.deepEqual([...shown, ...more, ...idle, ...(section.owns ?? [])].sort(), sectionKeys(section).sort())
  }
})

test("the tools' own settings are the same on both sides", () => {
  const rust = fs.readFileSync(new URL('../src-tauri/src/external.rs', import.meta.url), 'utf8')
  const kept = new Map([...rust.matchAll(/^    (?:opti|mfg)\("([^"]+)", Kind::(\w+)(?:\((?:([\d.]+), ([\d.]+)|&\[([^\]]*)\])\))?\)/gm)].map(m => [m[1], m]))
  for (const field of externalFields) {
    const other = kept.get(field.id)
    assert.ok(other, field.id)
    const kind = { Flag: 'switch', Dynamic: 'choice' }[other[2]] ?? other[2].toLowerCase()
    assert.equal(kind, field.kind, field.id)
    if (other[2] === 'Choice') assert.deepEqual(other[5].split(', ').map(word => JSON.parse(word)), field.choices.map(([value]) => value), field.id)
    if (field.kind === 'number') assert.deepEqual([Number(other[3]), Number(other[4])], [field.min, field.max], field.id)
    kept.delete(field.id)
  }
  // These have a control of another kind: the multiplier, and two notes with a button that undoes what is in the way.
  assert.deepEqual([...kept.keys()].sort(), ['mfg.xemfgFrames', 'opti.DLSS.RenderPresetOverride', 'opti.Menu.OverlayMenu'])
})

test("the tools' settings are shown only where the tool uses them", () => {
  const shown = (tool, card) => externalFields.filter(f => f.tool === tool && f.tab === 'framegen' && externalUsed(f, card)).map(f => f.id.replace(/^\w+\./, ''))
  const rtx40 = { nvidia: true, rtx50: false, maker: 'xemfg', values: {} }
  const has = (list, ...ids) => assert.deepEqual(ids.map(id => list.includes(id)), ids.map(() => true), list.join())
  const hasNot = (list, ...ids) => assert.deepEqual(ids.map(id => list.includes(id)), ids.map(() => false), list.join())

  // OptiScaler: its override of the game's DLSS is for RTX 50 with Streamline, its own output for the others. One left on in the file changes nothing.
  hasNot(shown('optiscaler', { ...rtx40, maker: 'optiscaler', values: { 'opti.DLSSG.OverrideForceDMFG': 'on' } }), 'DLSSG.OverrideForceDMFG', 'DLSSG.ForceDMFG', 'DLSSG.FramerateTargetDMFG')
  hasNot(shown('optiscaler', { nvidia: true, rtx50: true, streamline: false, maker: 'optiscaler', values: { 'opti.DLSSG.OverrideForceDMFG': 'on' } }), 'DLSSG.OverrideForceDMFG', 'DLSSG.FramerateTargetDMFG')
  has(shown('optiscaler', { nvidia: true, rtx50: true, maker: 'optiscaler', values: { 'opti.DLSSG.OverrideForceDMFG': 'on' } }), 'DLSSG.OverrideForceDMFG', 'DLSSG.FramerateTargetDMFG')
  has(shown('optiscaler', { nvidia: false, rtx50: false, maker: 'optiscaler', values: { 'opti.DLSSG.ForceDMFG': 'on' } }), 'DLSSG.ForceDMFG', 'DLSSG.FramerateTargetDMFG')

  // XeMFG behind the game's Streamline has a fixed count and no limit; with the swap chain its own it has both.
  const values = { 'mfg.xemfgDynamic': 'on' }
  hasNot(shown('mfg', { ...rtx40, values }), 'xemfgDynamic', 'xemfgTargetFps', 'xemfgRounding', 'latencyPacing', 'reflexFrameLimitFps', 'mode')
  has(shown('mfg', { ...rtx40, values }), 'xemfgStreamline', 'xemfgBlockHudless')
  has(shown('mfg', { ...rtx40, values: { ...values, 'mfg.xemfgStreamline': '2' } }), 'xemfgDynamic', 'xemfgTargetFps', 'xemfgRounding', 'latencyPacing', 'reflexFrameLimitFps')
  has(shown('mfg', { nvidia: false, rtx50: false, maker: 'xemfg', values }), 'xemfgDynamic', 'xemfgTargetFps', 'reflexFrameLimitFps')

  // With DLSS: no manual limit beside the dynamic multiplier.
  has(shown('mfg', { ...rtx40, maker: 'dlss' }), 'mode', 'dlssgPreset', 'reflexFrameLimitFps')
  hasNot(shown('mfg', { ...rtx40, maker: 'dlss', values: { 'mfg.mode': 'on' } }), 'reflexFrameLimitFps', 'xemfgBlockHudless')
})
