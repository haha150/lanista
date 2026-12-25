// @ts-check
// `@type` JSDoc annotations allow editor autocompletion and type checking
// (when paired with `@ts-check`).
// There are various equivalent ways to declare your Docusaurus config.
// See: https://docusaurus.io/docs/api/docusaurus-config

import {themes as prismThemes} from 'prism-react-renderer';

/** @type {import('@docusaurus/types').Config} */
const config = {
  title: 'Lanista',
  tagline: 'Cyber Ranges for Everyone',
  favicon: 'img/favicon.ico',

  // Set the production url of your site here
  url: 'https://haha150.github.io',
  // Set the /<baseUrl>/ pathname under which your site is served
  // For GitHub pages deployment, it is often '/<projectName>/'
  baseUrl: '/lanista/',

  // GitHub pages deployment config.
  // If you aren't using GitHub pages, you don't need these.
  organizationName: 'haha150', // Usually your GitHub org/user name.
  projectName: 'lanista', // Usually your repo name.

  onBrokenLinks: 'throw',

  markdown: {
    mermaid: true,
    hooks: {
      onBrokenMarkdownLinks: 'warn',
    },
  },


  // Even if you don't use internationalization, you can use this field to set
  // useful metadata like html lang. For example, if your site is Chinese, you
  // may want to replace "en" with "zh-Hans".
  i18n: {
    defaultLocale: 'en',
    locales: ['en'],
  },

  themes: ["docusaurus-json-schema-plugin", "@docusaurus/theme-mermaid"],

  plugins: [
    [
      '@docusaurus/plugin-client-redirects',
      {
        redirects: [
          { from: '/docs/cli', to: '/docs/using-lanista/cli' },
          { from: '/docs/blueprints', to: '/docs/using-lanista/blueprints' },
          { from: '/docs/templates', to: '/docs/using-lanista/templates' },
          { from: '/docs/snapshots', to: '/docs/using-lanista/snapshots' },
          { from: '/docs/roles', to: '/docs/using-lanista/roles' },
          { from: '/docs/tags', to: '/docs/using-lanista/tags' },
          { from: '/docs/sharing', to: '/docs/using-lanista/sharing' },
          { from: '/docs/file-share', to: '/docs/using-lanista/file-share' },
          { from: '/docs/passwords', to: '/docs/using-lanista/passwords' },
          { from: '/docs/cluster', to: '/docs/infrastructure-operations/cluster' },
          { from: '/docs/storage', to: '/docs/infrastructure-operations/storage' },
          { from: '/docs/networking', to: '/docs/infrastructure-operations/networking' },
          { from: '/docs/DNS', to: '/docs/infrastructure-operations/DNS' },
          { from: '/docs/nexus-cache', to: '/docs/infrastructure-operations/nexus-cache' },
          { from: '/docs/updating', to: '/docs/infrastructure-operations/updating' },
          { from: '/docs/admin', to: '/docs/administration/admin' },
          { from: '/docs/security', to: '/docs/administration/security' },
          { from: '/docs/sso', to: '/docs/administration/sso' },
        ],
      },
    ],
  ],

  presets: [
    [
      'classic',
      /** @type {import('@docusaurus/preset-classic').Options} */
      ({
        docs: {
          sidebarPath: './sidebars.js',
        },
        blog: {
          showReadingTime: true,
          // Please change this to your repo.
          // Remove this to remove the "edit this page" links.
          //editUrl:
          //  'https://github.com/facebook/docusaurus/tree/main/packages/create-docusaurus/templates/shared/',
        },
        theme: {
          customCss: './src/css/custom.css',
        },
      }),
    ],
  ],

  themeConfig:
    /** @type {import('@docusaurus/preset-classic').ThemeConfig} */
    ({
      // Replace with your project's social card
      image: 'img/logo.png',
      colorMode: {
        defaultMode: 'dark',
        disableSwitch: false,
        respectPrefersColorScheme: false,
      },
      navbar: {
        title: 'Lanista',
        logo: {
          alt: 'Lanista Logo',
          src: 'img/logo.svg',
        },
        items: [
          {
            label: 'Quick Start',
            position: 'left',
            to: 'docs/category/quick-start'
          },
          {
            label: 'Docs', 
            position: 'left',
            to: 'docs/intro'
          },
          {
            label: 'API',
            position: 'left',
            href: 'pathname:///api/index.html'
          },
          {
            label: 'GitHub',
            position: 'right',
            href: 'https://github.com/haha150/lanista'
          },
        ],
      },
      footer: {
        style: 'dark',
        links: [
          {
            title: 'Docs',
            items: [
              {
                label: 'Quick Start',
                to: '/docs/category/quick-start',
              },
              {
                label: 'Docs',
                to: '/docs/intro',
              },
            ],
          },
          {
            title: 'Community',
            items: [
            //   {
            //     label: 'Stack Overflow',
            //     href: 'https://stackoverflow.com/questions/tagged/docusaurus',
            //   },
              {
                label: 'GitHub Issues',
                href: 'https://github.com/haha150/lanista/issues',
              },
            //   {
            //     label: 'Twitter',
            //     href: 'https://twitter.com/docusaurus',
            //   },
            ],
          },
          {
            title: 'More',
            items: [
              {
                label: 'GitHub',
                href: 'https://github.com/haha150/lanista',
              },
            ],
          },
        ],
        copyright: `Lanista, AGPL-3.0. Copyright and attribution: <a href="https://github.com/haha150/lanista/blob/main/NOTICE">NOTICE</a>`,
      },
      prism: {
        theme: prismThemes.github,
        darkTheme: prismThemes.dracula,
        additionalLanguages: ['bash', 'powershell', 'yaml', 'shell-session', 'ini'],
        magicComments: [
          // Remember to extend the default highlight class name as well!
          {
            className: 'theme-code-block-highlighted-line',
            line: 'highlight-next-line',
            block: {start: 'highlight-start', end: 'highlight-end'},
          },
          {
            className: 'code-block-terminal-command-local',
            line: 'terminal-command-local',
          },
          {
            className: 'code-block-terminal-command-lanista',
            line: 'terminal-command-lanista',
          },
          {
            className: 'code-block-terminal-command-user1',
            line: 'terminal-command-user1',
          },
          {
            className: 'code-block-terminal-command-user-at-debian',
            line: 'terminal-command-user-at-debian',
          },
          {
            className: 'code-block-terminal-command-root-at-debian',
            line: 'terminal-command-root-at-debian',
          },          
          {
            className: 'code-block-terminal-command-powershell',
            line: 'terminal-command-powershell',
          },
          {
            className: 'code-block-terminal-command-lanista-root',
            line: 'terminal-command-lanista-root',
          },
          {
            className: 'code-block-terminal-command-goad',
            line: 'terminal-command-goad',
          },
        ],
      },
      mermaid: {
        theme: {light: 'neutral', dark: 'dark'},
      },
    }),
};

export default config;
