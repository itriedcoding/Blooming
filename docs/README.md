# Blooming documentation site

Static HTML, one hand-written stylesheet and ~130 lines of vanilla JavaScript.
There is no build step, no CDN and no external font request. Every page works
when opened directly from disk.

## Serve locally

```bash
python3 -m http.server 8080 --directory docs
# open http://127.0.0.1:8080
```

## Deploy

The site is published to GitHub Pages by [`.github/workflows/pages.yml`](../.github/workflows/pages.yml)
on every push to `main` that changes `docs/`:

**https://itriedcoding.github.io/Blooming/**

The repository's **Settings → Pages → Build and deployment → Source** must be
set to **GitHub Actions** once. The automatic `GITHUB_TOKEN` cannot create a
Pages site (the `enablement` option only works with a personal access token or
a GitHub App holding `administration:write` and `pages:write`), so this is a
one-time owner action. After it is set, every push to `main` that changes
`docs/` deploys automatically, or run the `Docs` workflow manually from the
Actions tab.

Every link and asset reference is relative, so the project subpath
(`/Blooming/`) works without configuration. `.nojekyll` is included to skip
Jekyll processing.

### Other static hosts

Copy the contents of this directory behind any static host. Example Nginx server:

```nginx
server {
    listen 443 ssl http2;
    server_name docs.example.com;
    root /var/www/blooming-docs;
    index index.html;

    location / {
        try_files $uri $uri/ =404;
    }
}
```

Or serve it from the panel origin under `/docs` by copying `docs/` into the
panel's frontend directory and linking it from the UI.

## Editing

- Navigation is duplicated in each page's sidebar; keep the `data-nav` value in
  sync with the page's `<body data-page="...">`.
- Add `id` attributes to headings; the JavaScript appends anchor links and the
  CI link checker validates every `page.html#anchor`.
- Code blocks use `<div class="code" data-lang="bash"><pre><code>…</code></pre></div>`.
  Copy buttons are injected automatically.
- `architecture.md` is the source architecture document; `architecture.html` is
  its rendered counterpart. Keep both in sync when the design changes.

## Checks

```bash
node --check docs/assets/app.js
# the CI job also verifies internal links and anchors
```
