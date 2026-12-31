import { api, type ProblemReport } from "../lib/api";
import { useApp } from "../lib/store";
import { ReportDialog } from "./ReportDialog";

/** "Report a problem", for every place someone can get stuck. `where` tells the zWork team which. */
export function ReportProblem({ where, onClose }: { where: ProblemReport["where"]; onClose: () => void }) {
  const signedIn = useApp((s) => !!s.user);
  return (
    <ReportDialog
      title="Report a problem"
      description="Sends your note and zWork's error logs to the zWork team. Your messages, replies, files and keys are left out."
      noteLabel="What went wrong?"
      placeholder="What were you doing, and what happened instead?"
      askEmail={!signedIn}
      send={(note, email) => api.reportProblem({ note, where, ...(email && { email }) })}
      onClose={onClose}
    />
  );
}
