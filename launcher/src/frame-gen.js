// Frame generation as three launch modes that exclude each other, and in each what makes the frames. All of it is kept
// in the settings there have always been, so a config from before means what it did and nothing has to be moved:
//
//   normal      optiscalerXefg off, useMfgUnlocker off   the game's own frame generation, nothing added to the start
//   optiscaler  optiscalerXefg on                        OptiScaler with dlssg-to-xefg
//   mfg         optiscalerXefg off, useMfgUnlocker on    MFG-Unlocker, with DLSS or with XeSS (xemfgStandalone)

import { GAME_MOST } from './optiscaler-multiplier.js'
import { xemfgActive } from './xemfg-multiplier.js'

export const FG_MODES = ['normal', 'optiscaler', 'mfg']

const isOff = value => ['', 'off', 'default'].includes(value ?? '')
const isOther = generator => ['fsr', 'xess'].includes(generator ?? '')

/** How many times the frames a choice such as "3x" stands for. */
export function timesOf(value) {
  return isOff(value) ? 0 : Number.parseInt(value, 10) || 0
}

/** The mode of a start. OptiScaler goes before MFG-Unlocker, as in process.rs. */
export function fgMode(launch) {
  return launch.optiscalerXefg ? 'optiscaler' : launch.useMfgUnlocker ? 'mfg' : 'normal'
}

/** What a mode is kept as. The choices made inside the other modes stay as they are, for the way back. */
export function modeChanges(mode) {
  return { optiscalerXefg: mode === 'optiscaler', useMfgUnlocker: mode === 'mfg' }
}

/** What can make the frames in a mode. Beside a GeForce card OptiScaler has nothing to switch: it runs with the mode. */
export function fgMakers(mode, nvidia) {
  if (mode === 'optiscaler') return nvidia ? ['off', 'optiscaler'] : ['optiscaler']
  if (mode === 'mfg') return nvidia ? ['off', 'dlss', 'xemfg'] : ['off', 'xemfg']
  return ['off', 'auto', ...(nvidia ? ['dlss'] : []), 'fsr', 'xess']
}

/** What makes the frames with the choices made now, wanted in this mode or not (`fgConflict`). */
export function fgMaker({ launch, frameGeneration, generator, nvidia }) {
  const mode = fgMode(launch)
  const own = isOff(frameGeneration) ? 'off' : ['dlss', 'fsr', 'xess'].includes(generator) ? generator : 'auto'
  if (own !== 'off' && isOther(generator) && mode !== 'normal') return own
  // On a GeForce card both take the place of DLSS's pictures, so the game has to make some. Elsewhere it must not.
  if (mode === 'optiscaler') return nvidia && own === 'off' ? 'off' : 'optiscaler'
  if (mode === 'mfg' && xemfgActive(launch, frameGeneration, generator)) return nvidia && own === 'off' ? 'off' : 'xemfg'
  // (Auto is DLSS wherever the unlocker has something to do.)
  return mode === 'mfg' && own === 'auto' && nvidia ? 'dlss' : own
}

/** What to write for a choice inside a mode. Only what has to change is named. */
export function makerChanges(maker, { launch, frameGeneration, generator, nvidia }) {
  const change = { launch: {}, settings: {} }
  const mode = fgMode(launch)
  const xemfg = maker === 'xemfg'
  if (mode === 'mfg' && (nvidia ? maker !== 'off' : true) && launch.xemfgStandalone !== xemfg) change.launch.xemfgStandalone = xemfg
  const gameOn = maker !== 'off' && (nvidia || !['xemfg', 'optiscaler'].includes(maker))
  if (gameOn && isOff(frameGeneration)) change.settings.frame_generation = maker === 'optiscaler' ? `${Math.min(launch.optiscalerXefgMultiplier, GAME_MOST)}x` : '2x'
  if (!gameOn && !isOff(frameGeneration)) change.settings.frame_generation = 'default'
  if (!gameOn) return change
  const now = generator || 'default'
  // (Either goes with DLSS's pictures, which Auto is as well.)
  const wants = maker === 'auto' ? 'default' : ['xemfg', 'optiscaler'].includes(maker) || mode === 'mfg' ? (isOther(now) ? 'dlss' : now) : maker
  if (wants !== now) change.settings.frame_generator = wants
  return change
}

/** What stands against the mode: another generator, or two that would both make frames. */
export function fgConflict({ launch, frameGeneration, generator, nvidia }) {
  const mode = fgMode(launch)
  if (mode === 'normal' || isOff(frameGeneration)) return undefined
  if (isOther(generator)) return nvidia ? 'generator' : 'twice'
  return !nvidia && (mode === 'optiscaler' || launch.xemfgStandalone) ? 'twice' : undefined
}

/** The most frames for a drawn one that `maker` can show here. `dlss`: what DLSS makes on this card in this mode, 0 for none. */
export function mostFrames(maker, { nvidia, intel, dlss }) {
  switch (maker) {
    case 'off': return 0
    case 'dlss': return dlss
    // Without DLSS's, Auto takes FSR's.
    case 'auto': return nvidia && dlss ? dlss : 2
    case 'xess': return intel ? 4 : 2
    case 'fsr': return 2
    default: return 6
  }
}

/**
 * On a GeForce card OptiScaler puts its count into what either engine asks of Streamline. Without Streamline's files
 * DLSS is asked directly, for no more than the game's own setting has.
 */
export function optiscalerMost({ nvidia, streamline }) {
  return nvidia && streamline === false ? GAME_MOST : 6
}

/**
 * What the next start should show, as far as it can be known beforehand.
 * `unlocker`, `optiscaler`: what their own settings say of the number.
 */
export function expectedFrames(state) {
  const { launch, unlocker, optiscaler } = state
  const maker = fgMaker(state)
  const asked = timesOf(state.frameGeneration)
  const most = mostFrames(maker, state)
  switch (maker) {
    case 'off': return { maker, asked: 0, most, shows: 0, owner: 'tequila' }
    case 'optiscaler':
      if (optiscaler?.dynamic) return { maker, asked, most, shows: null, owner: 'optiscaler', target: optiscaler.target }
      return { maker, asked, most, shows: Math.min(launch.optiscalerXefgMultiplier, optiscalerMost(state)), owner: 'optiscaler' }
    case 'xemfg':
      if (unlocker?.dynamic) return { maker, asked, most, shows: null, owner: 'unlocker', target: unlocker.target }
      // (Without a number in its settings a start writes the game's there.)
      return { maker, asked, most, shows: unlocker?.times ?? (asked || null), owner: 'unlocker' }
    case 'dlss':
      if (fgMode(launch) === 'mfg' && launch.dlssInt8 === 'off') {
        if (unlocker?.dlssDynamic) return { maker, asked, most, shows: null, owner: 'unlocker', target: unlocker.dlssTarget }
        // (Less than the game asks for goes back to following it with a start: `following` in xemfg.rs.)
        if (unlocker?.dlssFixed > asked) return { maker, asked, most, shows: unlocker.dlssFixed, owner: 'unlocker' }
      }
      return { maker, asked, most, shows: Math.min(asked, most), owner: 'tequila' }
    default: return { maker, asked, most, shows: Math.min(asked, most), owner: 'tequila' }
  }
}
