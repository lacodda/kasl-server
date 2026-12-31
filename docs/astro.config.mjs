// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

// A github.io project site, so the pages are served under a base path. Moving
// to a domain of its own means a CNAME in ./public, `site` set to that domain
// and no `base` at all - the two arrangements do not mix.
export default defineConfig({
	site: 'https://lacodda.github.io',
	base: '/kasl-server',
	integrations: [
		starlight({
			title: 'kasl-server',
			description:
				'Team server for kasl: collects work-time data from employees’ kasl agents and turns it into dashboards, reports, and personal pages.',
			logo: {
				src: './src/assets/logo.svg',
				alt: 'kasl-server',
			},
			favicon: '/favicon.svg',
			// The touch icon and the unfurl picture are written by
			// `lyrn assets`. og:image is absolute because Open Graph wants it
			// so; the file it names is the one GitHub shows for the repository.
			head: [
				{ tag: 'link', attrs: { rel: 'apple-touch-icon', href: '/kasl-server/apple-touch-icon.png' } },
				{
					tag: 'meta',
					attrs: {
						property: 'og:image',
						content: 'https://raw.githubusercontent.com/lacodda/kasl-server/main/assets/social-preview.png',
					},
				},
				{ tag: 'meta', attrs: { property: 'og:image:width', content: '1280' } },
				{ tag: 'meta', attrs: { property: 'og:image:height', content: '640' } },
				{ tag: 'meta', attrs: { name: 'twitter:card', content: 'summary_large_image' } },
			],
			customCss: ['./src/styles/brand.css'],
			social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/lacodda/kasl-server' }],
			editLink: {
				baseUrl: 'https://github.com/lacodda/kasl-server/edit/main/docs/',
			},
			sidebar: [
				{ label: 'Getting Started', slug: 'getting-started' },
				{
					label: 'Guides',
					items: [{ autogenerate: { directory: 'guides' } }],
				},
				{
					// By hand, in the order a reader needs them: thirty pages in the
					// alphabet's order put "Access to pay" first and the API ninth.
					// tests/release_consistency.rs holds this to the folder.
					label: 'Reference',
					items: [
						{
							label: 'The API',
							items: ['reference/every-endpoint', 'reference/api', 'reference/the-bi-api', 'reference/webhooks'],
						},
						{
							label: "The team's hours",
							items: [
								'reference/the-teams-hours',
								'reference/who-is-working-now',
								'reference/where-to-look',
								'reference/what-needs-attention',
								'reference/the-month-as-a-shape',
								'reference/the-timesheet',
								'reference/reports-and-approval',
								'reference/notes-on-a-day',
								'reference/exporting-hours',
								'reference/the-calendar-and-the-norm',
								'reference/employment',
							],
						},
						{
							label: 'Your own page',
							items: ['reference/reading-your-own-days', 'reference/what-you-are-told', 'reference/earnings'],
						},
						{
							label: 'Pay',
							collapsed: true,
							items: [
								'reference/access-to-pay',
								'reference/pay-terms',
								'reference/accruals',
								'reference/piecework',
								'reference/bonuses-and-deductions',
								'reference/the-teams-pay',
								'reference/pay-periods',
								'reference/currencies-and-rates',
							],
						},
						{
							label: 'Running the server',
							items: ['reference/configuration', 'reference/the-audit-log', 'reference/server-metrics'],
						},
					],
				},
				{
					label: 'Concepts',
					items: [{ autogenerate: { directory: 'concepts' } }],
				},
			],
		}),
	],
});
