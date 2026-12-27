# The site of Fluxio

The guide, in English and in French, at <https://suixz.github.io/fluxio/>. Made with [Starlight](https://starlight.astro.build).

```bash
npm ci
npm run dev      # Shows it at http://localhost:4321/fluxio/
npm run build    # Also checks every link.
scripts/build-all.sh   # As it goes online: with the older versions.
```

## When a feature changes

The pull request of a feature also changes its page, in both languages:

- `src/content/docs/<page>.mdx` in English, `src/content/docs/fr/<page>.mdx` in French.
- `<New in="1.1" />` under the title of what is new. It shows until 2.0, where only what 2.x brings is new.
- The pictures, if the screen has changed: `scripts/shots.sh` takes them all again, on Linux.
  Look at each one afterwards.

## When a version is out

Its pull request adds a title such as `## 1.1` to `whats-new.mdx`, in both languages. The release draft is refused without
it. A major version starts a new list: 2.0 removes every `## 1.x`, which the changelog keeps, and every `<New in="1.x" />`.

The menu at the top opens the guide of an older version. The pull request of 1.2 also adds 1.1 to `versions.json`, with the
last commit of `main` before the first feature of 1.2: the release draft is refused without it. In 2.0, keep only the last
1.x there.

It also puts its number in the links of the main README, such as `/fluxio/1.2/`: the README of an old version then opens the
guide of that version.

News only come with the first two numbers. The third one, as in 1.1.1, is for security and dependencies.

Before each release, read the whole site and the README of the repository again, pictures included.

The site goes online when the release is published. To fix a text in between, run the **Site** workflow by hand on
`main`: it puts online all that `main` holds.
