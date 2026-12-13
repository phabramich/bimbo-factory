// A single line weight for the project navigation and review commands.
const strokes = {
  overview: 'M3 19V5h14v14H3Zm0-6h7v6m0-14v4m7 1h-4',
  mrs: 'M5 8v7m0-12a2 2 0 1 0 .01 0M5 15a2 2 0 1 0 .01 0M15 15a2 2 0 1 0 .01 0M15 15V9a4 4 0 0 0-4-4H9m2-2L9 5l2 2',
  pipelines: 'M4 3a2 2 0 1 0 .01 0M16 13a2 2 0 1 0 .01 0M6 5h8a2.5 2.5 0 0 1 0 5H6a2.5 2.5 0 0 0 0 5h8',
  branches: 'M5 7v7M5 3a2 2 0 1 0 .01 0M5 14a2 2 0 1 0 .01 0M15 3a2 2 0 1 0 .01 0M15 7c0 6-10 2-10 7',
  commits: 'M2 10h4m8 0h4m-8-4a4 4 0 1 0 .01 0',
  artifacts: 'M3 6l7-4 7 4v8l-7 4-7-4ZM3 6l7 4 7-4m-7 4v8M6.5 4l7 4',
  library: 'M3 3h4v14H3zM7 3h4v14H7zM11 4l3.5-1 3.5 13-3.5 1Z',
  standards:
    'M4 4h3m5 0h4M4 10h7m5 0h0M4 16h1m5 0h6M9 2a2 2 0 1 0 .01 0M13 8a2 2 0 1 0 .01 0M7 14a2 2 0 1 0 .01 0',
  analysis: 'M3 12V3h9m5 5v9H8M5 15l10-10M9 5h6v6',
  external: 'M5 15 15 5M6 5h9v9',
  download: 'M10 2v10m-4-4 4 4 4-4M3 13v4h14v-4',
  copy: 'M7 7h10v10H7ZM4 13H3V3h10v1',
  menu: 'M2 5h16M2 10h16M2 15h16',
  plus: 'M3 10h14M10 3v14',
  search: 'M8 2a6 6 0 1 0 .01 0M12.5 12.5l5 5',
  pass: 'M10 2a8 8 0 1 0 .01 0M6.5 10 9 12.5l4.5-5',
  fail: 'M10 2a8 8 0 1 0 .01 0M7.5 7.5l5 5m0-5-5 5',
  warn: 'M10 2 1.5 17h17ZM10 7v4m0 3v.2',
};
export type Icon = keyof typeof strokes;
export function icon(name: Icon): string {
  return `<svg aria-hidden="true" class="icon" viewBox="0 0 20 20" fill="none" stroke="currentColor"
    stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="${strokes[name]}"/></svg>`;
}
