import { Link } from "./Link";

export function Tabs({ base, current, tabs }: { base: string; current: string; tabs: [string, string][] }) {
  return (
    <nav aria-label="Sections" className="subnav">
      {tabs.map(([id, label]) => (
        <Link key={id} to={`${base}/${id}`} className={id === current ? "current" : undefined}>
          {label}
        </Link>
      ))}
    </nav>
  );
}
