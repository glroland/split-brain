import { Icon } from "./Icon";
import { MenuButton } from "./MenuButton";
import { navigate } from "./router";
import type { Domain } from "./types";

/** Says which domain is open, and drops a menu of the others. */
export function DomainMenu({ domains, current, fallback }: { domains: Domain[]; current: Domain | null; fallback: string }) {
  const name = current?.name ?? fallback;
  return (
    <MenuButton
      menu="Domains"
      className="domain-switch"
      label={`Domain: ${name}`}
      items={domains.map((domain) => ({
        label: domain.name,
        checked: domain.id === current?.id,
        onSelect: () => navigate(`/d/${domain.id}`),
      }))}
    >
      <Icon name="domain" />
      <span className="domain-label">{name}</span>
    </MenuButton>
  );
}
