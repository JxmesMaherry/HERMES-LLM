import { useEffect, useState } from "react";
import { FolderArchive } from "lucide-react";
import ArchiveConversations from "./ArchiveConversations";
import ArchiveMemories from "./ArchiveMemories";
import ArchiveSharing from "./ArchiveSharing";
import { bridge, errorText } from "./bridge";
import { Button, Heading } from "./components";
import type { Controls } from "./Setup";
import type {
  ArchiveReport,
  ArchiveStatus,
  ArchiveVerification,
  MemorySource,
  SharingDraft,
} from "./types";

export default function Archive({
  busy,
  run,
  sharingDraft,
  clearSharingDraft,
}: Pick<Controls, "busy" | "run"> & {
  sharingDraft?: SharingDraft | null;
  clearSharingDraft?: () => void;
}) {
  const [status, setStatus] = useState<ArchiveStatus | null>(null);
  const [statusError, setStatusError] = useState("");
  const [memorySource, setMemorySource] = useState<MemorySource | null>(null);
  const [memoryRefresh, setMemoryRefresh] = useState(0);
  const [report, setReport] = useState<ArchiveReport | null>(null);
  const [verification, setVerification] = useState<ArchiveVerification | null>(
    null,
  );

  useEffect(() => {
    let mounted = true;
    void bridge.archiveStatus().then(
      (current) => {
        if (mounted) setStatus(current);
      },
      (error: unknown) => {
        if (mounted) setStatusError(errorText(error));
      },
    );
    return () => {
      mounted = false;
    };
  }, []);

  async function refresh() {
    const refreshed = await bridge.archiveStatus();
    setStatus(refreshed);
    if (refreshed.state !== "ready") setMemorySource(null);
    setStatusError("");
  }

  async function select(create: boolean) {
    const selected = await bridge.chooseArchive(create);
    if (selected) {
      setStatus(selected);
      setMemorySource(null);
      clearSharingDraft?.();
      setStatusError("");
      setReport(null);
      setVerification(null);
    }
  }

  return (
    <>
      <Heading eyebrow="LOCAL STORAGE" title="Portable archive" />
      <section className="panel">
        <div className="section-heading">
          <FolderArchive size={20} aria-hidden="true" />
          <h2>Archive location</h2>
        </div>
        <p>
          Prepare and unlock an encrypted drive before selecting it. Creating an
          archive makes an Anamnesis folder inside your selection. To resume on
          another Mac, open the Anamnesis folder on the drive.
        </p>
        {status && status.state !== "unconfigured" && (
          <p className="path">{status.location.path}</p>
        )}
        {status?.state === "ready" && (
          <p role="status">
            {status.summary.documents.toLocaleString()}{" "}
            {status.summary.documents === 1 ? "original" : "originals"} ·{" "}
            {(status.summary.bytes / 1024 ** 2).toLocaleString(undefined, {
              maximumFractionDigits: 2,
            })}{" "}
            MiB
          </p>
        )}
        {status?.state === "unavailable" && (
          <p role="status">{status.detail}</p>
        )}
        {statusError && <p role="alert">{statusError}</p>}
        <div className="button-row">
          <Button
            disabled={!!busy}
            onClick={() => void run("Creating archive…", () => select(true))}
          >
            Create archive
          </Button>
          <Button
            secondary
            disabled={!!busy}
            onClick={() => void run("Opening archive…", () => select(false))}
          >
            Open existing archive
          </Button>
          <Button
            secondary
            disabled={!!busy}
            onClick={() => void run("Checking archive…", refresh)}
          >
            Check drive
          </Button>
        </div>
      </section>
      {status?.state === "ready" && (
        <section className="panel archive-documents">
          <h2>Original documents</h2>
          <p>
            Copy PDFs, text files and Markdown into the archive. Select up to
            100 files at a time, each up to 50 MiB. Reimporting an edited file
            keeps its previous copy. Import provider conversations in the
            section below.
          </p>
          <div className="button-row">
            <Button
              disabled={!!busy}
              onClick={() =>
                void run("Importing originals…", async () => {
                  const result = await bridge.importArchiveFiles();
                  if (result) {
                    setReport(result);
                    setVerification(null);
                    await refresh();
                  }
                })
              }
            >
              Import documents
            </Button>
            <Button
              secondary
              disabled={!!busy}
              onClick={() =>
                void run("Verifying fingerprints…", async () => {
                  setVerification(await bridge.verifyArchive());
                })
              }
            >
              Verify archive
            </Button>
          </div>
          {report && (
            <div role="status">
              <p>
                {report.added} added · {report.unchanged} already archived ·{" "}
                {report.failed} failed
              </p>
              <Issues issues={report.issues} />
            </div>
          )}
          {verification && (
            <div role="status">
              <p>
                {verification.checked} checked · {verification.failed} failed
              </p>
              <Issues issues={verification.issues} />
            </div>
          )}
          {status.summary.recent.length > 0 && (
            <>
              <h3>Recent imports</h3>
              <ul>
                {status.summary.recent.map((file) => (
                  <li key={file.id}>{file.filename}</li>
                ))}
              </ul>
            </>
          )}
        </section>
      )}
      {status?.state === "ready" && (
        <div key={`${status.location.id}:${status.location.path}`}>
          <ArchiveConversations
            busy={busy}
            run={run}
            onImported={() => setVerification(null)}
            onRemember={setMemorySource}
          />
          <ArchiveMemories
            busy={busy}
            run={run}
            pendingSource={memorySource}
            refreshToken={memoryRefresh}
            clearSource={() => setMemorySource(null)}
            onChange={() => setVerification(null)}
          />
          <ArchiveSharing
            archiveId={status.location.id}
            sourceDraft={
              sharingDraft?.archiveId === status.location.id
                ? sharingDraft
                : null
            }
            clearSource={() => clearSharingDraft?.()}
            busy={busy}
            run={run}
            onAccept={() => {
              setVerification(null);
              setMemoryRefresh((value) => value + 1);
            }}
          />
        </div>
      )}
    </>
  );
}

function Issues({ issues }: { issues: string[] }) {
  return issues.length > 0 ? (
    <ul>
      {issues.map((issue, index) => (
        <li key={index}>{issue}</li>
      ))}
    </ul>
  ) : null;
}
