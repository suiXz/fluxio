// @ts-check
import starlight from '@astrojs/starlight';
import { defineConfig } from 'astro/config';
import imageZoom from 'starlight-image-zoom';
import linksValidator from 'starlight-links-validator';

const page = (slug, label, fr) => ({ slug, label, translations: { fr } });

export default defineConfig({
  site: 'https://suixz.github.io',
  base: '/fluxio',
  trailingSlash: 'always',
  integrations: [
    starlight({
      title: 'Fluxio',
      description: 'A fast, visual Git GUI for macOS, Linux and Windows. Free and open source.',
      logo: { src: './src/assets/fluxio.svg' },
      favicon: '/favicon.svg',
      defaultLocale: 'root',
      locales: { root: { label: 'English', lang: 'en' }, fr: { label: 'Français', lang: 'fr' } },
      social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/suiXz/fluxio' }],
      editLink: { baseUrl: 'https://github.com/suiXz/fluxio/edit/main/site/' },
      tableOfContents: { minHeadingLevel: 2, maxHeadingLevel: 2 },
      customCss: ['@fontsource-variable/inter', './src/styles/fluxio.css'],
      components: { SiteTitle: './src/components/SiteTitle.astro' },
      plugins: [imageZoom(), linksValidator()],
      sidebar: [
        {
          label: 'Get started',
          translations: { fr: 'Démarrer' },
          items: [
            page('install', 'Install', 'Installer'),
            page('first-launch', 'First launch', 'Premier lancement'),
            page('open-or-clone', 'Open or clone a repository', 'Ouvrir ou cloner un dépôt'),
          ],
        },
        {
          label: 'Every day',
          translations: { fr: 'Au quotidien' },
          items: [
            page('graph', 'Read the graph', 'Lire le graphe'),
            page('commit', 'Commit', 'Commiter'),
            page('branches', 'Branches', 'Branches'),
            page('pull-and-push', 'Pull and push', 'Pull et push'),
            page('stash', 'Stash', 'Stash'),
            page('diff', 'Read a diff', 'Lire un diff'),
            page('search', 'Search the history', 'Chercher dans l’historique'),
          ],
        },
        {
          label: 'Going further',
          translations: { fr: 'Aller plus loin' },
          items: [
            page('merge', 'Merge and conflicts', 'Merge et conflits'),
            page('rebase', 'Rebase and cherry-pick', 'Rebase et cherry-pick'),
            page('undo', 'Undo and go back', 'Annuler et revenir en arrière'),
            page('tags', 'Tags', 'Tags'),
            page('worktrees', 'Worktrees', 'Worktrees'),
            page('submodules', 'Submodules', 'Submodules'),
            page('hooks', 'Git hooks', 'Git hooks'),
            page('gitflow', 'Git flow', 'Git flow'),
            page('patches', 'Patches', 'Patchs'),
            page('large-repositories', 'Large files and repositories', 'Gros fichiers et gros dépôts'),
          ],
        },
        {
          label: 'Customize',
          translations: { fr: 'Personnaliser' },
          items: [
            page('settings', 'Settings and themes', 'Réglages et thèmes'),
            page('profiles', 'Profiles, keys and signatures', 'Profils, clés et signatures'),
            page('editor-and-terminal', 'Editor and terminal', 'Éditeur et terminal'),
            page('shortcuts', 'Keyboard shortcuts', 'Raccourcis clavier'),
          ],
        },
        {
          label: 'Help',
          translations: { fr: 'Aide' },
          items: [
            page('git-words', 'The words of git', 'Les mots de git'),
            page('faq', 'Frequent questions', 'Questions fréquentes'),
            page('report', 'Report a problem', 'Signaler un problème'),
            page('whats-new', 'What’s new', 'Nouveautés'),
          ],
        },
      ],
    }),
  ],
});
