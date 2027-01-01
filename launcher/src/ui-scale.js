/** The size of the launcher itself. It has nothing to do with the game's scaling or with the display scale of Windows. */
export const UI_SCALE_KEY = 'tequila.uiScale'
export const UI_SCALE_DEFAULT = '1'
export const UI_SCALE_CHOICES = [
  ['auto', 'Auto'],
  ['0.9', '90%'],
  ['1', '100%'],
  ['1.15', '115%'],
  ['1.3', '130%'],
]

/** Without a choice of the user, or with one that is not known, it is 100 %. Auto counts only when it was picked. */
export function uiScaleOf(saved) {
  return UI_SCALE_CHOICES.some(([value]) => value === saved) ? saved : UI_SCALE_DEFAULT
}
