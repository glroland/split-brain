import { Icon } from "./Icon";
import { Link } from "./Link";
import { MenuButton } from "./MenuButton";
import { navigate } from "./router";

/** What the New menu asks the screen to start, beyond going to a page. */
export type NewChoice = "forum" | "folder" | "import";

/**
 * Two controls: a "+" that starts a markdown document at once, and New, which
 * lists every kind of thing you can create.
 */
export function NewMenu({ base, current, onChoose }: { base: string; current: boolean; onChoose: (choice: NewChoice) => void }) {
  const start = (type: string) => () => navigate(`${base}/new?type=${type}`);
  return (
    <span className="new-controls">
      <Link to={`${base}/new`} className={`new-quick${current ? " current" : ""}`} label="New markdown document">
        <Icon name="plus" />
      </Link>
      <MenuButton
        menu="Create"
        className="nav-button"
        arrow={false}
        items={[
          { label: "Markdown Document", onSelect: () => navigate(`${base}/new`) },
          { label: "Text File", onSelect: start("text") },
          { label: "YAML File", onSelect: start("yaml") },
          { label: "JSON File", onSelect: start("json") },
          { label: "CSV Table", onSelect: start("csv") },
          { label: "Forum", onSelect: () => onChoose("forum") },
          null,
          { label: "Folder", onSelect: () => onChoose("folder") },
          null,
          { label: "Import from URL", onSelect: () => onChoose("import") },
          { label: "Upload Files", onSelect: () => navigate(`${base}/upload`) },
        ]}
      >
        <Icon name="new" />
        New
      </MenuButton>
    </span>
  );
}
