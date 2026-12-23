/** Small line icons for buttons. Always beside text or a label, so hidden from screen readers. */
const paths = {
  check: "M5 12l5 5L20 7",
  domain: "M12 3l9 5-9 5-9-5 9-5zM3 13l9 5 9-5",
  close: "M6 6l12 12M18 6L6 18",
  edit: "M4 20h4L19 9l-4-4L4 16v4zM13.5 6.5l4 4",
  filter: "M3 5h18l-7 8v6l-4-2v-4z",
  folder: "M3 6h6l2 2h10v11H3z",
  history: "M3 12a9 9 0 1 0 3-6.7L3 8M3 4v4h4M12 8v4l3 2",
  move: "M5 12h14M13 6l6 6-6 6",
  new: "M6 3h8l5 5v13H6zM14 3v5h5M12.5 11v6M9.5 14h6",
  plus: "M12 5v14M5 12h14",
  reply: "M9 14L4 9l5-5M4 9h10a6 6 0 0 1 6 6v5",
  reset: "M20 12a8 8 0 1 1-2.3-5.7L20 8M20 3v5h-5",
  save: "M5 3h11l5 5v13H3V3zM7 3v6h9M7 21v-7h10v7",
  search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM16 16l5 5",
  shield: "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z",
  trash: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13",
  upload: "M12 16V4M7 9l5-5 5 5M4 20h16",
} as const;

export function Icon({ name }: { name: keyof typeof paths }) {
  return (
    <svg className="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={paths[name]} />
    </svg>
  );
}
