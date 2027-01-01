export type FgMode = 'normal' | 'optiscaler' | 'mfg'
export type FgMaker = 'off' | 'auto' | 'dlss' | 'fsr' | 'xess' | 'xemfg' | 'optiscaler'
export const FG_MODES: readonly FgMode[]

export interface FgLaunch {
  optiscalerXefg: boolean
  optiscalerXefgMultiplier: number
  xemfgStandalone: boolean
  useMfgUnlocker: boolean
  dlssInt8: string
  engine?: string
}

export interface FgState {
  launch: FgLaunch
  frameGeneration: string | undefined
  generator: string | undefined
  nvidia: boolean
  /** NVIDIA Streamline is there. Undefined: not known yet. */
  streamline?: boolean
}

export interface FgCard {
  nvidia: boolean
  intel: boolean
  dlss: number
}

export function timesOf(value: string | undefined): number
export function fgMode(launch: FgLaunch): FgMode
export function modeChanges(mode: FgMode): Pick<FgLaunch, 'optiscalerXefg' | 'useMfgUnlocker'>
export function fgMakers(mode: FgMode, nvidia: boolean): FgMaker[]
export function fgMaker(state: FgState): FgMaker
export function makerChanges(maker: FgMaker, state: FgState): { launch: Partial<FgLaunch>; settings: Record<string, string> }
export function fgConflict(state: FgState): 'generator' | 'twice' | undefined
export function mostFrames(maker: FgMaker, card: FgCard): number
export function optiscalerMost(state: Pick<FgState, 'nvidia' | 'streamline'>): number
export function expectedFrames(state: FgState & FgCard & {
  unlocker?: { times: number | null; dynamic: boolean; target: number | null; dlssDynamic?: boolean; dlssTarget?: number | null; dlssFixed?: number | null } | null
  optiscaler?: { dynamic: boolean; target: number | null } | null
}): {
  maker: FgMaker
  asked: number
  most: number
  /** null: only the unlocker knows. */
  shows: number | null
  owner: 'tequila' | 'optiscaler' | 'unlocker'
  target?: number | null
}
