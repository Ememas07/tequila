/** Whether Play should say first that Classic's shaders are not prepared for this version. `readyFor`: the version they were prepared for. */
export function warnAboutShaders(engine, version, readyFor) {
  return engine !== 'native' && !!version && readyFor !== version
}

/** Whether the process that just ended was Prepare Shaders, and ran to its end. */
export function shadersPrepared(process) {
  return !!process && !process.active && process.kind === 'shaders' && process.message === 'Prepare Shaders finished'
}
