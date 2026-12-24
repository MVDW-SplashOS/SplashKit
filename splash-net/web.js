// The browser's side of splash-net: give it to emcc with --js-library
addToLibrary({
  $splashNet__deps: ['splash_net_done', 'malloc'],
  $splashNet: {
    done(id, a, b, data) {
      const p = data?.length ? _malloc(data.length) : 0;
      if (p) HEAPU8.set(data, p);
      _splash_net_done(id, a, b, p, data?.length ?? 0);
      // the page runs GLib's main loop, and lets it sleep when nothing happens
      Module.gdk?.wake();
    },
  },
  splash_net_js_ask__deps: ['$splashNet', '$UTF8ToString'],
  splash_net_js_ask: (id, url, method, headers, body, len) => {
    const h = UTF8ToString(headers).split('\n').filter(Boolean).map((l) => [l.slice(0, l.indexOf(':')), l.slice(l.indexOf(':') + 1).trim()]);
    fetch(UTF8ToString(url), { method: UTF8ToString(method) || 'GET', headers: h, body: len ? HEAPU8.slice(body, body + len) : undefined })
      .then(async (r) => splashNet.done(id, r.status, 0, new Uint8Array(await r.arrayBuffer())))
      .catch(() => splashNet.done(id, -1, 0));
  },
  splash_net_js_picture__deps: ['$splashNet', '$UTF8ToString'],
  splash_net_js_picture: (id, url) => {
    (async () => {
      const r = await fetch(UTF8ToString(url));
      if (!r.ok) throw r.status;
      const image = await createImageBitmap(await r.blob());
      const c = new OffscreenCanvas(image.width, image.height).getContext('2d', { willReadFrequently: true });
      c.drawImage(image, 0, 0);
      splashNet.done(id, image.width, image.height, c.getImageData(0, 0, image.width, image.height).data);
    })().catch(() => splashNet.done(id, -1, 0));
  },
  splash_net_js_open__deps: ['$UTF8ToString'],
  splash_net_js_open: (url) => {
    const u = UTF8ToString(url);
    // an address of another app must not take the page away
    if (/^https?:/.test(u)) window.open(u, '_blank', 'noopener');
    else { const f = document.createElement('iframe'); f.hidden = true; f.src = u; document.body.append(f); setTimeout(() => f.remove(), 5000); }
  },
});
