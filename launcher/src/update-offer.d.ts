import type { UpdateInfo } from './types'

export function updateOffer(
  info: UpdateInfo | null | undefined,
): { install: boolean; link: 'tequila-releases' | 'tequila-dev-releases' } | null
