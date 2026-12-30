import assert from 'node:assert/strict'
import { test } from 'node:test'
import { updateOffer } from '../src/update-offer.js'

const found = {
  updateAvailable: true,
  customBuild: false,
  releaseUrl: 'https://github.com/recompdev/tequila/releases/tag/v9.0.0',
}

test('a release of the project installs an update by a click', () => {
  assert.deepEqual(updateOffer(found), { install: true, link: 'tequila-releases' })
})

test('a custom build only leads to the download page', () => {
  assert.deepEqual(updateOffer({ ...found, customBuild: true }), { install: false, link: 'tequila-releases' })
  assert.equal(updateOffer({ ...found, customBuild: undefined }).install, false)
  const dev = { ...found, customBuild: true, releaseUrl: 'https://github.com/Ememas07/tequila/releases/tag/v9.0.0-rc1' }
  assert.deepEqual(updateOffer(dev), { install: false, link: 'tequila-dev-releases' })
})

test('nothing is offered without an update', () => {
  for (const info of [null, undefined, { ...found, updateAvailable: false }]) assert.equal(updateOffer(info), null)
})
