import { useDomain } from "../context";
import { Tabs } from "../Tabs";
import { AuditList } from "./AuditList";
import { Changes } from "./Changes";
import { ChatSettings } from "./ChatSettings";
import { Members } from "./Members";

export function DomainAdmin({ tab }: { tab: string }) {
  const domain = useDomain();
  if (domain.role !== "admin") {
    return <p>Only a domain admin can open this screen.</p>;
  }
  const current = ["members", "changes", "audit", "chat"].includes(tab) ? tab : "members";
  return (
    <section>
      <h1>Administer {domain.name}</h1>
      <Tabs
        base={`/d/${domain.id}/admin`}
        current={current}
        tabs={[["members", "Members"], ["changes", "Changes"], ["audit", "Audit log"], ["chat", "AI chat"]]}
      />
      {current === "members" && <Members domainId={domain.id} archived={domain.archived} />}
      {current === "changes" && <Changes />}
      {current === "audit" && <AuditList url={`/domains/${domain.id}/audit`} />}
      {current === "chat" && <ChatSettings />}
    </section>
  );
}
