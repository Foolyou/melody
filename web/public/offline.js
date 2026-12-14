const name = 'melody-shell-' + self.melody.version
const files = self.melody.files

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(name).then((cache) =>
      cache.addAll(
        files.map(
          ({ path, integrity }) =>
            new Request(path, {
              credentials: 'omit',
              redirect: 'error',
              cache: 'no-store',
              integrity,
            }),
        ),
      ),
    ),
  )
})

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((entries) =>
        Promise.all(
          entries
            .filter((item) => item.startsWith('melody-shell-') && item !== name)
            .map((item) => caches.delete(item)),
        ),
      )
      .then(() => self.clients.claim()),
  )
})

self.addEventListener('fetch', (event) => {
  const request = event.request
  const url = new URL(request.url)
  if (
    request.method !== 'GET' ||
    url.origin !== self.location.origin ||
    url.search ||
    !files.some(({ path }) => path === url.pathname)
  )
    return
  event.respondWith(
    caches.open(name).then(async (cache) => {
      const response = await cache.match(url.pathname)
      return response || fetch(request)
    }),
  )
})
