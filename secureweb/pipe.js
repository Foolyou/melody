addEventListener('message', function setup(event) {
  if (event.source !== parent || event.ports.length !== 1) return
  removeEventListener('message', setup)
  const port = event.ports[0]
  const abort = () => port.postMessage({ type: 'disconnect' })
  try {
    const url = new URL(event.data)
    if (
      url.protocol !== 'wss:' ||
      url.pathname !== '/v2/link' ||
      url.search ||
      url.hash ||
      url.username ||
      url.password
    )
      throw Error()
    const socket = new WebSocket(url)
    socket.binaryType = 'arraybuffer'
    socket.onopen = () => port.postMessage({ type: 'open' })
    socket.onerror = abort
    socket.onclose = abort
    socket.onmessage = ({ data }) => {
      if (typeof data === 'string' && data.length <= 512) port.postMessage({ type: 'proof', data })
      else if (data instanceof ArrayBuffer && data.byteLength && data.byteLength <= 131072)
        port.postMessage({ type: 'bytes', data }, [data])
      else {
        socket.close()
        abort()
      }
    }
    port.onmessage = ({ data }) => {
      if (data === null) {
        socket.close()
        return
      }
      if (socket.readyState !== 1 || socket.bufferedAmount > 32 * 1024 * 1024) {
        abort()
        return
      }
      socket.send(data)
    }
  } catch {
    abort()
  }
})
