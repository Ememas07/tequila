import { t } from './i18n'
import type { UpdateInfo } from './types'

/** Asks which earlier version to go back to. Escape is Cancel: undefined. */
export function askWhichVersion(versions: readonly UpdateInfo[]): Promise<string | undefined> {
  const dialog = document.createElement('dialog')
  dialog.className = 'ask-dialog'
  dialog.tabIndex = -1
  dialog.setAttribute('aria-labelledby', 'go-back-title')
  dialog.setAttribute('aria-describedby', 'go-back-what go-back-options')
  dialog.innerHTML = `
    <h2 id="go-back-title">Go back to an earlier version?</h2>
    <p id="go-back-what">It is downloaded from GitHub, verified and installed over this one, then the launcher restarts. Saves, mods and game files stay as they are.</p>
    <p id="go-back-options">Launcher options that the earlier version does not have go back to their defaults, also for when you update again. The newer version is still offered as an update.</p>
    <div class="ask-buttons">
      <button type="button" class="btn ghost" data-answer="">Cancel</button>
    </div>`
  const buttons = dialog.querySelector('.ask-buttons')!
  for (const { latestVersion, source } of versions) {
    const button = document.createElement('button')
    button.type = 'button'
    button.className = 'btn'
    button.dataset.answer = latestVersion
    // (`source`: MAIN and DEV in src-tauri/src/updater.rs.)
    button.textContent = source === 'GitHub' ? t('Official v{0}', latestVersion) : t('Dev build v{0}', latestVersion)
    buttons.append(button)
  }
  document.body.append(dialog)
  return new Promise(resolve => {
    dialog.addEventListener('click', event => {
      const button = (event.target as Element).closest<HTMLElement>('[data-answer]')
      if (button) dialog.close(button.dataset.answer)
    })
    // The page behind has keys of its own; the dialog closes itself on Escape.
    dialog.addEventListener('keydown', event => event.stopPropagation())
    dialog.addEventListener('close', () => {
      dialog.remove()
      resolve(dialog.returnValue || undefined)
    })
    dialog.showModal()
    // The focus is in the popup, but on no button: an Enter still held must not answer.
    dialog.focus()
  })
}
