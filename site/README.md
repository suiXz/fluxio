# The site of Fluxio

The guide, in English and in French, at <https://suixz.github.io/fluxio/>. Made with [Starlight](https://starlight.astro.build).

```bash
npm ci
npm run dev      # Shows it at http://localhost:4321/fluxio/
npm run build    # Also checks every link.
```

## When a feature changes

The pull request of a feature also changes its page, in both languages:

- `src/content/docs/<page>.mdx` in English, `src/content/docs/fr/<page>.mdx` in French.
- `<New in="1.1" />` under the title of what is new. It shows while 1.1 is the current version, then goes away.
- The pictures, if the screen has changed: `scripts/shots.sh` takes them all again, on Linux.
  Look at each one afterwards.

## When a version is out

Its pull request adds a title such as `## 1.1` to `whats-new.mdx`, in both languages. The release draft is refused without
it. The site goes online when the release is published. To fix a text in between, run the **Site** workflow by hand on
`main`: it puts online all that `main` holds.
