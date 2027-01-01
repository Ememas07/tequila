import type { ProcessStatus } from './types'

export function warnAboutShaders(engine: string, version: string, readyFor: string | null): boolean
export function shadersPrepared(process: ProcessStatus | null | undefined): boolean
