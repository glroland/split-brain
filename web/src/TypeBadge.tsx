import { typeBadge } from "./names";

/**
 * A document's type as a small code in a solid colour box, such as MD or F.
 * It is for the eye: the row's name stands for the document, and Properties
 * gives the type in words, so a screen reader skips the badge.
 */
export function TypeBadge({ kind }: { kind: string }) {
  const { code, family } = typeBadge(kind);
  return (
    <span className={`type-badge ${family}`} data-type={kind} aria-hidden="true">
      {code}
    </span>
  );
}
