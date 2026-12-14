importScripts('/assets/go.js')
self.rejectTunnel = () => {
  postMessage({ type: 'invalid' })
  self.close()
}
self.emitCiphertext = (bytes) => postMessage({ type: 'bytes', bytes }, [bytes.buffer])
self.deliverPlaintext = (text) => postMessage({ type: 'message', text })
self.authenticated = (group) => postMessage({ type: 'ready', group })
self.onmessage = async ({ data }) => {
  try {
    if (data.type === 'start' && !self.trustAnchor) {
      self.trustAnchor = data.cert
      const go = new Go()
      const { instance } = await WebAssembly.instantiateStreaming(
        fetch('/assets/session.wasm', { credentials: 'omit', redirect: 'error' }),
        go.importObject,
      )
      await go.run(instance)
      self.rejectTunnel()
    } else if (
      data.type === 'bytes' &&
      data.bytes instanceof Uint8Array &&
      data.bytes.byteLength > 0 &&
      data.bytes.byteLength <= 131072
    )
      self.ingest(data.bytes)
    else if (data.type === 'send' && typeof data.text === 'string' && data.text.length <= 300000)
      self.transmit(data.text)
    else self.rejectTunnel()
  } catch {
    self.rejectTunnel()
  }
}
