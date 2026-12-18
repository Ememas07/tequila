/**
 * Cinematic Tequila Signature Splash Intro.
 *
 * Uses an animated SVG stroke-dashoffset mask aligned pixel-for-pixel over the
 * real chrome `tequila-logo.png` (560x276):
 *   1. The "T" pops and draws smoothly (0 -> 300ms)
 *   2. "equila" writes across in cursive motion (240 -> 860ms)
 *   3. The curved signature underline sweeps underneath (780 -> 1120ms)
 *   4. Smooth fade reveal into the launcher (~1.35s total)
 *
 * Instant skip on any click or keypress from frame 0 — never forced.
 */

export function playSignatureSplash(
  host: HTMLElement,
  logoUrl: string,
  backdropUrl?: string,
): void {
  if (document.getElementById('teq-splash')) return

  const reduceMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
  if (reduceMotion) return

  const splash = document.createElement('div')
  splash.id = 'teq-splash'
  splash.className = 'teq-splash'
  splash.setAttribute('role', 'presentation')
  splash.innerHTML = `
    <div class="teq-splash-backdrop" ${backdropUrl ? `style="background-image:url('${backdropUrl}')"` : ''}></div>
    <div class="teq-splash-vignette"></div>
    <div class="teq-splash-stage">
      <div class="teq-splash-glow" aria-hidden="true"></div>
      <svg class="teq-splash-svg" viewBox="0 0 560 276" width="440" height="217" aria-label="Tequila">
        <defs>
          <mask id="teq-sig-mask" maskUnits="userSpaceOnUse" x="0" y="0" width="560" height="276">
            <rect x="0" y="0" width="560" height="276" fill="black" />
            <!-- 1. "T" top crossbar + stem -->
            <path class="sig-stroke sig-t-bar"
              d="M 4 122 Q 112 78 224 44"
              fill="none" stroke="white" stroke-width="58" stroke-linecap="round" pathLength="100" />
            <path class="sig-stroke sig-t-stem"
              d="M 118 82 L 30 264"
              fill="none" stroke="white" stroke-width="52" stroke-linecap="round" pathLength="100" />
            <!-- 2. "equila" cursive sweep -->
            <path class="sig-stroke sig-equila"
              d="M 96 188 C 122 142, 168 122, 152 162 C 134 202, 118 206, 168 176 C 204 148, 246 104, 240 124 C 228 164, 200 226, 188 264 M 234 156 C 266 116, 286 92, 276 134 C 264 176, 292 166, 326 100 C 310 144, 304 166, 344 138 C 368 118, 378 86, 368 118 C 356 154, 384 140, 448 16 C 424 72, 400 132, 424 134 C 454 134, 496 66, 502 82 C 488 124, 514 126, 558 74"
              fill="none" stroke="white" stroke-width="64" stroke-linecap="round" stroke-linejoin="round" pathLength="100" />
            <!-- Dot over the "i" + top sparkles -->
            <circle class="sig-dot sig-i-dot" cx="384" cy="58" r="26" fill="white" />
            <!-- 3. Signature underline swash -->
            <path class="sig-stroke sig-underline"
              d="M 68 268 Q 272 192 430 172 Q 486 168 492 212"
              fill="none" stroke="white" stroke-width="46" stroke-linecap="round" pathLength="100" />
            <!-- Soft full-frame lock at completion so every chrome sparkle shows 100% -->
            <rect class="sig-final-fill" x="0" y="0" width="560" height="276" fill="white" />
          </mask>
        </defs>
        <image href="${logoUrl}" x="0" y="0" width="560" height="276" mask="url(#teq-sig-mask)" preserveAspectRatio="xMidYMid meet" />
      </svg>
      <div class="teq-splash-sub">VICE CITY &middot; PC RUNTIME</div>
    </div>
    <div class="teq-splash-skip">Click anywhere to skip</div>
  `

  host.appendChild(splash)

  let dismissed = false
  let autoTimer = 0

  const dismiss = (fast: boolean) => {
    if (dismissed) return
    dismissed = true
    window.clearTimeout(autoTimer)
    window.removeEventListener('keydown', onKey, true)
    splash.classList.add(fast ? 'is-skip' : 'is-leaving')
    window.setTimeout(() => {
      splash.remove()
    }, fast ? 170 : 380)
  }

  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Meta' || e.key === 'Control' || e.key === 'Alt' || e.key === 'Shift') return
    dismiss(true)
  }

  splash.addEventListener('pointerdown', () => dismiss(true), { once: true })
  window.addEventListener('keydown', onKey, true)

  // Auto-dismiss right after the signature underline completes.
  autoTimer = window.setTimeout(() => dismiss(false), 1480)
}
