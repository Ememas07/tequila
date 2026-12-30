/** What the banner offers of a found update, or `null` where there is none. Only a release of the project installs one by a
 *  click: in a build of somebody's own it would replace that build's changes, so it leads to the download page instead. */
export function updateOffer(info) {
  if (!info?.updateAvailable) return null
  const link = String(info.releaseUrl ?? '').toLowerCase().startsWith('https://github.com/ememas07/') ? 'tequila-dev-releases' : 'tequila-releases'
  return { install: info.customBuild === false, link }
}
