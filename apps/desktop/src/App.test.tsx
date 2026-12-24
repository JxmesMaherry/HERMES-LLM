import { describe, expect, it, vi } from "vitest";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import App from "./App";
import ArchiveConversations from "./ArchiveConversations";
import ArchiveMemories from "./ArchiveMemories";
import ArchiveSharing from "./ArchiveSharing";
import PasswordDialog from "./PasswordDialog";
import AccountRecovery from "./AccountRecovery";
import Dashboard from "./Dashboard";
import Setup, { type Controls } from "./Setup";
import Knowledge from "./Knowledge";
import Chat from "./Chat";
import { bridge } from "./bridge";
import type { Config, Health, StreamEvent } from "./types";
vi.mock("./bridge", async () => {
  const actual = await vi.importActual<typeof import("./bridge")>("./bridge");
  return {
    ...actual,
    bridge: {
      ...actual.bridge,
      config: vi.fn(),
      save: vi.fn(async (settings: Config) => settings),
      credentialStatus: vi.fn(async () => ({ exists: true, unlocked: false })),
      createCredentials: vi.fn(async () => {}),
      recoveryAccounts: vi.fn(async () => ({
        accounts: [{ id: "owner", name: "Owner", email: "owner@example.test" }],
      })),
      resetLocalAccount: vi.fn(async () => {}),
      health: vi.fn(),
      models: vi.fn(async () => []),
      knowledge: vi.fn(async () => []),
      lastSync: vi.fn(async () => ({ attempt: null, success: null })),
      unlock: vi.fn(async () => {}),
      history: vi.fn(async () => []),
      saveHistory: vi.fn(async () => {}),
      chat: vi.fn(),
      askArchive: vi.fn(),
      archiveSource: vi.fn(),
      openArchiveOriginal: vi.fn(),
      archiveSharing: vi.fn(async () => ({
        directory: null,
        approved: [],
        suggestions: [],
        unreadable: 0,
      })),
      approveArchivePassage: vi.fn(async () => {}),
      archiveStatus: vi.fn(async () => ({ state: "unconfigured" })),
      chooseArchive: vi.fn(),
      backupSetupStatus: vi.fn(async () => null),
      setupBackup: vi.fn(),
      resumeBackup: vi.fn(),
      exportRecoveryKey: vi.fn(async () => true),
      tailscaleSetupStatus: vi.fn(),
      enableTailscale: vi.fn(),
      importArchiveFiles: vi.fn(),
      verifyArchive: vi.fn(),
      archiveConversations: vi.fn(async () => ({ total: 0, entries: [] })),
      importArchiveConversations: vi.fn(),
      archiveConversation: vi.fn(),
      archiveMemories: vi.fn(async () => ({ total: 0, entries: [] })),
      archiveMemory: vi.fn(),
      saveArchiveMemory: vi.fn(),
      deleteArchiveMemory: vi.fn(),
      preview: vi.fn(),
      sync: vi.fn(),
      open: vi.fn(),
    },
    errorText: (e: unknown) => String(e),
  };
});
const config: Config = {
  port: 3000,
  model: "qwen3:4b-instruct",
  folder: "/tmp/My Documents",
  knowledge_id: "test-kb",
  theme: "dark",
  setup_complete: false,
  allow_downloads: false,
  max_file_mb: 20,
};
const health: Health = {
  docker: { state: "stopped", detail: "Open Docker Desktop" },
  ollama: { state: "missing", detail: "Install Ollama" },
  backend: { state: "failed", detail: "Health check failed" },
  authenticated: false,
  credentials_unlocked: true,
  folder: { state: "ready", detail: "/tmp/My Documents" },
  data_dir: "/tmp/hermes",
};
function controls(): Controls {
  return {
    config,
    health,
    models: [],
    knowledge: [],
    busy: "",
    save: vi.fn(async () => {}),
    run: async (_n, action) => {
      await action();
    },
    refresh: vi.fn(async () => {}),
    chooseFolder: vi.fn(async () => {}),
  };
}
describe("honest prerequisite states", () => {
  it("shows failed, missing and stopped service states", () => {
    render(
      <Dashboard
        {...controls()}
        navigate={vi.fn()}
        sync={{ attempt: null, success: null }}
      />,
    );
    expect(screen.getByText("failed")).toBeVisible();
    expect(screen.getByText("missing")).toBeVisible();
    expect(screen.getByText("stopped")).toBeVisible();
    expect(
      screen.getByText(
        "Selected model is unavailable. Choose or download a model.",
      ),
    ).toBeVisible();
  });
  it("does not let setup pass unavailable prerequisites", () => {
    render(<Setup {...controls()} finish={vi.fn()} />);
    expect(screen.getByRole("button", { name: /Continue/ })).toBeDisabled();
    expect(screen.getByText("Install Ollama")).toBeVisible();
  });
});
describe("safe document synchronisation", () => {
  it("previews deletion names and retains them unless explicitly confirmed", async () => {
    vi.mocked(bridge.preview).mockResolvedValue({
      id: "preview",
      added: 1,
      modified: 0,
      unchanged: 2,
      skipped: 0,
      deletions: ["old.txt"],
      scanned: 3,
    });
    const props = controls();
    props.health = { ...health, authenticated: true };
    render(
      <Knowledge
        {...props}
        sync={{ attempt: null, success: null }}
        reloadSync={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Preview changes" }));
    expect(await screen.findByText("old.txt")).toBeVisible();
    expect(screen.getByRole("checkbox")).not.toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Sync now" }));
    await waitFor(() =>
      expect(bridge.sync).toHaveBeenCalledWith(
        "preview",
        false,
        expect.any(Function),
      ),
    );
  });
});
describe("chat integration", () => {
  it("streams an authenticated backend response and saves desktop history", async () => {
    vi.mocked(bridge.chat).mockImplementation(
      async (
        _id,
        _model,
        _messages,
        _rag,
        update: (e: StreamEvent) => void,
      ) => {
        update({
          choices: [{ delta: { content: "A response from the mocked API" } }],
        });
      },
    );
    const report = vi.fn();
    render(
      <Chat
        config={config}
        models={[{ name: config.model, size: 3e9 }]}
        connected
        report={report}
      />,
    );
    await waitFor(() => expect(bridge.history).toHaveBeenCalled());
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), {
      target: { value: "A test question" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send message" }));
    expect(
      await screen.findByText("A response from the mocked API"),
    ).toBeVisible();
    await waitFor(() =>
      expect(bridge.saveHistory).toHaveBeenLastCalledWith([
        expect.objectContaining({
          messages: [
            { role: "user", content: "A test question" },
            { role: "assistant", content: "A response from the mocked API" },
          ],
        }),
      ]),
    );
  });
  it("disables sending when local services are unavailable", () => {
    render(
      <Chat config={config} models={[]} connected={false} report={vi.fn()} />,
    );
    expect(screen.getByRole("button", { name: "Send message" })).toBeDisabled();
  });
});

it("sets up a new archive, recovery key and private access through the first-run screens", async () => {
  vi.mocked(bridge.config).mockResolvedValue({
    ...config,
    archive_setup_seen: false,
  });
  vi.mocked(bridge.health).mockResolvedValue({
    ...health,
    credentials_unlocked: false,
    docker: { state: "running", detail: "Docker ready" },
    ollama: { state: "running", detail: "Ollama ready" },
  });
  vi.mocked(bridge.models).mockResolvedValue([
    { name: config.model, size: 100 },
  ]);
  vi.mocked(bridge.chooseArchive).mockResolvedValue({
    state: "ready",
    location: { id: "archive-id", path: "/Volumes/Archive/Anamnesis" },
    summary: { documents: 0, bytes: 0, recent: [] },
  });
  vi.mocked(bridge.setupBackup).mockResolvedValue({
    repository: "/Volumes/Backup/Anamnesis-Archive-Repository",
    scheduled: true,
    last_success: 10,
    last_error: null,
  });
  const connected = {
    state: "connected",
    owner: "owner@example.test",
    hostname: "mini.example.ts.net",
    url: null,
  } as const;
  vi.mocked(bridge.tailscaleSetupStatus)
    .mockResolvedValueOnce({ ...connected, https_ready: false })
    .mockResolvedValue({ ...connected, https_ready: true });
  vi.mocked(bridge.enableTailscale).mockResolvedValue(
    "https://mini.example.ts.net:7443",
  );

  render(<App />);
  expect(
    await screen.findByRole("heading", {
      name: "Set up your Anamnesis archive",
    }),
  ).toBeVisible();
  expect(
    screen.queryByRole("button", { name: "Unlock Anamnesis" }),
  ).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "Create on SSD" }));
  await screen.findByText("/Volumes/Archive/Anamnesis");
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose backup drive" }));
  await screen.findByText("Automatic backups are on");
  expect(screen.getByRole("button", { name: "Continue" })).toBeDisabled();
  fireEvent.click(screen.getByRole("button", { name: "Save recovery key…" }));
  await screen.findByText("Recovery key copy saved");
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  await screen.findByRole("heading", { name: "Local model" });
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  await screen.findByRole("button", { name: "Open Tailscale DNS settings" });
  expect(bridge.enableTailscale).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Check connection" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Enable private access" }),
  );
  await screen.findByText("https://mini.example.ts.net:7443");
  expect(bridge.enableTailscale).toHaveBeenCalledWith(
    config.model,
    "owner@example.test",
  );
  fireEvent.click(screen.getByRole("button", { name: "Finish setup" }));
  await waitFor(() =>
    expect(bridge.save).toHaveBeenCalledWith(
      expect.objectContaining({ archive_setup_seen: true }),
    ),
  );
});

it("reconnects an existing HERMES backup only after the owner confirms", async () => {
  vi.mocked(bridge.config).mockResolvedValue({
    ...config,
    archive_setup_seen: false,
  });
  vi.mocked(bridge.archiveStatus).mockResolvedValueOnce({
    state: "ready",
    location: { id: "existing-id", path: "/Volumes/SSD/HERMES" },
    summary: { documents: 8, bytes: 800, recent: [] },
  });
  const previous = {
    repository: "/Volumes/Backup/Hermes-Archive-Repository",
    scheduled: false,
    last_success: 10,
    last_error: null,
  };
  vi.mocked(bridge.backupSetupStatus).mockResolvedValueOnce(previous);
  vi.mocked(bridge.resumeBackup).mockResolvedValueOnce({
    ...previous,
    scheduled: true,
  });
  render(<App />);
  await screen.findByText("/Volumes/SSD/HERMES");
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));
  const resume = await screen.findByRole("button", {
    name: "Resume automatic backups",
  });
  expect(bridge.resumeBackup).not.toHaveBeenCalled();
  fireEvent.click(resume);
  await screen.findByText("Automatic backups are on");
  expect(bridge.resumeBackup).toHaveBeenCalledOnce();
});

it("waits for a user-entered Anamnesis password and never unlocks on refresh", async () => {
  vi.mocked(bridge.health).mockClear();
  vi.mocked(bridge.config).mockResolvedValue({
    ...config,
    setup_complete: true,
  });
  vi.mocked(bridge.health).mockResolvedValue({
    ...health,
    credentials_unlocked: false,
  });
  render(<App />);
  const unlock = await screen.findByRole("button", {
    name: "Unlock Anamnesis",
  });
  expect(bridge.unlock).not.toHaveBeenCalled();
  // The password banner can render before the initial single-flight refresh settles.
  await act(async () => {});
  await act(async () => {
    fireEvent(window, new Event("focus"));
  });
  await waitFor(() => expect(bridge.health).toHaveBeenCalledTimes(2));
  expect(bridge.unlock).not.toHaveBeenCalled();
  fireEvent.click(unlock);
  expect(bridge.unlock).not.toHaveBeenCalled();
  fireEvent.change(screen.getByLabelText("Anamnesis password"), {
    target: { value: "a known Anamnesis password" },
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Unlock for this session" }),
  );
  await waitFor(() =>
    expect(bridge.unlock).toHaveBeenCalledWith("a known Anamnesis password"),
  );
});

it("creates an encrypted-vault password only after matching confirmation", async () => {
  const done = vi.fn(async () => {});
  render(
    <PasswordDialog
      status={{ exists: false, unlocked: false }}
      onClose={vi.fn()}
      onDone={done}
    />,
  );
  // Recovery must remain reachable if the old vault/container is missing but data remains.
  fireEvent.click(
    screen.getByRole("button", {
      name: "Recover an existing setup? Reset saved sign-ins",
    }),
  );
  expect(screen.getByRole("checkbox")).not.toBeChecked();
  expect(
    screen.getByRole("button", { name: "Save Anamnesis password" }),
  ).toBeDisabled();
  fireEvent.click(
    screen.getByRole("button", { name: "Back to password setup" }),
  );
  fireEvent.change(screen.getByLabelText("New Anamnesis password"), {
    target: { value: "my new known password" },
  });
  expect(
    screen.getByRole("button", { name: "Save Anamnesis password" }),
  ).toBeDisabled();
  fireEvent.change(screen.getByLabelText("Confirm new Anamnesis password"), {
    target: { value: "my new known password" },
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Save Anamnesis password" }),
  );
  await waitFor(() =>
    expect(bridge.createCredentials).toHaveBeenCalledWith(
      "my new known password",
      "my new known password",
      false,
    ),
  );
});
it("requires explicit consent before resetting saved sign-ins", () => {
  render(
    <PasswordDialog
      status={{ exists: true, unlocked: false }}
      onClose={vi.fn()}
      onDone={vi.fn()}
    />,
  );
  fireEvent.click(
    screen.getByRole("button", {
      name: "Forgot your Anamnesis password? Reset saved sign-ins",
    }),
  );
  fireEvent.change(screen.getByLabelText("New Anamnesis password"), {
    target: { value: "another known password" },
  });
  fireEvent.change(screen.getByLabelText("Confirm new Anamnesis password"), {
    target: { value: "another known password" },
  });
  expect(
    screen.getByRole("button", { name: "Save Anamnesis password" }),
  ).toBeDisabled();
  fireEvent.click(screen.getByRole("checkbox"));
  expect(
    screen.getByRole("button", { name: "Save Anamnesis password" }),
  ).toBeEnabled();
});
it("recovers only the selected local account after explicit confirmation", async () => {
  render(<AccountRecovery onDone={vi.fn(async () => {})} />);
  fireEvent.click(
    screen.getByRole("button", { name: "Forgot your local account password?" }),
  );
  await screen.findByRole("option", { name: "Owner · owner@example.test" });
  fireEvent.change(screen.getByLabelText("New local account password"), {
    target: { value: "my known account password" },
  });
  fireEvent.change(screen.getByLabelText("Confirm new password"), {
    target: { value: "my known account password" },
  });
  expect(
    screen.getByRole("button", { name: "Reset password and sign in" }),
  ).toBeDisabled();
  fireEvent.click(screen.getByRole("checkbox"));
  fireEvent.click(
    screen.getByRole("button", { name: "Reset password and sign in" }),
  );
  await waitFor(() =>
    expect(bridge.resetLocalAccount).toHaveBeenCalledWith(
      "owner@example.test",
      "my known account password",
      "my known account password",
      true,
    ),
  );
});

it("reopens an archive, imports originals and reports failed verification", async () => {
  vi.mocked(bridge.config).mockResolvedValue({
    ...config,
    setup_complete: true,
  });
  vi.mocked(bridge.health).mockResolvedValue(health);
  const location = { path: "/Volumes/Fixtures/Anamnesis", id: "archive-id" };
  vi.mocked(bridge.chooseArchive).mockResolvedValue({
    state: "ready",
    location,
    summary: { documents: 0, bytes: 0, recent: [] },
  });
  vi.mocked(bridge.archiveStatus).mockResolvedValueOnce({
    state: "unavailable",
    location,
    detail: "Connect and unlock the drive.",
  });
  vi.mocked(bridge.archiveStatus).mockResolvedValueOnce({
    state: "ready",
    location,
    summary: {
      documents: 1,
      bytes: 26,
      recent: [{ id: "document-id", filename: "Sample note.md" }],
    },
  });
  vi.mocked(bridge.importArchiveFiles).mockResolvedValue({
    added: 1,
    unchanged: 0,
    failed: 0,
    issues: [],
  });
  vi.mocked(bridge.verifyArchive).mockResolvedValue({
    checked: 1,
    failed: 1,
    issues: ["Sample note.md — The stored original does not match."],
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Archive" }));
  expect(
    await screen.findByText("Connect and unlock the drive."),
  ).toBeVisible();
  expect(screen.queryByRole("button", { name: "Import documents" })).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: "Open existing archive" }),
  );
  expect(bridge.chooseArchive).toHaveBeenCalledWith(false);
  fireEvent.click(
    await screen.findByRole("button", { name: "Import documents" }),
  );
  expect(await screen.findByText("Sample note.md")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Verify archive" }));
  expect(await screen.findByText("1 checked · 1 failed")).toBeVisible();
});

it("imports a Claude export and opens the archived transcript", async () => {
  vi.mocked(bridge.archiveConversations).mockResolvedValueOnce({
    total: 0,
    entries: [],
  });
  vi.mocked(bridge.archiveConversations).mockResolvedValueOnce({
    total: 1,
    entries: [
      {
        id: "fixture-revision",
        title: "Fictional research notes",
        provider: "claude",
        messages: 1,
        imported_at: 1_700_000_000,
      },
    ],
  });
  vi.mocked(bridge.importArchiveConversations).mockResolvedValue({
    added: 1,
    unchanged: 0,
    failed: 0,
    issues: [],
  });
  vi.mocked(bridge.archiveConversation).mockResolvedValue({
    provider: "claude",
    source_id: "fixture-chat",
    title: "Fictional research notes",
    created_at: null,
    transcript_note: null,
    messages: [
      { role: "assistant", text: "An archived answer.", created_at: null },
    ],
  });
  render(<ArchiveConversations {...controls()} onImported={() => {}} />);
  await screen.findByText("Your imported conversations will appear here.");
  fireEvent.click(screen.getByRole("button", { name: "Import Claude export" }));
  expect(bridge.importArchiveConversations).toHaveBeenCalledWith("claude");
  fireEvent.click(
    await screen.findByRole("button", { name: "Fictional research notes" }),
  );
  expect(await screen.findByText("An archived answer.")).toBeVisible();
  expect(bridge.archiveConversation).toHaveBeenCalledWith("fixture-revision");
});

it("saves an explicit memory linked to its imported snapshot", async () => {
  const clearSource = vi.fn();
  vi.mocked(bridge.saveArchiveMemory).mockResolvedValue("memory-id");
  vi.mocked(bridge.archiveMemory).mockResolvedValue({
    id: "memory-id",
    source: {
      snapshot_id: "snapshot-id",
      provider: "claude",
      title: "Research chat",
    },
    revisions: [
      {
        title: "Review method",
        text: "Read both judgments.",
        saved_at: 1700000000,
      },
    ],
  });
  const props = { ...controls(), clearSource, onChange: vi.fn() };
  const { rerender } = render(
    <ArchiveMemories
      {...props}
      pendingSource={{
        snapshot_id: "snapshot-id",
        provider: "claude",
        title: "Research chat",
      }}
    />,
  );
  expect(bridge.saveArchiveMemory).not.toHaveBeenCalled();
  fireEvent.change(screen.getByLabelText("Memory title"), {
    target: { value: "Review method" },
  });
  fireEvent.change(screen.getByLabelText("Memory text"), {
    target: { value: "Read both judgments." },
  });
  fireEvent.click(screen.getByRole("button", { name: "Save memory" }));
  await waitFor(() =>
    expect(bridge.saveArchiveMemory).toHaveBeenCalledWith({
      mode: "create",
      source_id: "snapshot-id",
      title: "Review method",
      text: "Read both judgments.",
    }),
  );
  await waitFor(() => expect(clearSource).toHaveBeenCalled());
  rerender(<ArchiveMemories {...props} pendingSource={null} />);
  expect(
    await screen.findByRole("button", { name: "View source conversation" }),
  ).toBeVisible();
});

it("uses semantic archive search without writing local history and opens a scanned page citation", async () => {
  const source = {
    archive_id: "archive",
    id: "pdf-id",
    kind: "document" as const,
    part: 2,
    chunk: 0,
  };
  vi.mocked(bridge.saveHistory).mockClear();
  vi.mocked(bridge.askArchive).mockImplementation(
    async (_id, _model, _question, _semantic, update) => {
      update({
        archive_sources: [
          {
            source,
            title: "Ruling.pdf",
            location: "Page 2 · OCR",
            excerpt: "The hearing starts Friday.",
          },
        ],
      });
      update({
        choices: [{ delta: { content: "The hearing starts Friday [1]." } }],
      });
    },
  );
  vi.mocked(bridge.archiveSource).mockResolvedValue({
    title: "Ruling.pdf",
    location: "Page 2 · OCR",
    text: "The hearing starts Friday.",
    can_open_original: true,
  });
  render(
    <Chat
      config={config}
      models={[
        { name: config.model, size: 1 },
        { name: "nomic-embed-text:v1.5", size: 1 },
      ]}
      connected={false}
      ollamaOnline
      report={vi.fn()}
    />,
  );
  fireEvent.click(screen.getByRole("checkbox", { name: "Use SSD archive" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Message" }), {
    target: { value: "When is the hearing?" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Send message" }));
  expect(
    await screen.findByText("The hearing starts Friday [1]."),
  ).toBeVisible();
  expect(bridge.saveHistory).not.toHaveBeenCalled();
  expect(bridge.askArchive).toHaveBeenCalledWith(
    expect.any(String),
    config.model,
    "When is the hearing?",
    true,
    expect.any(Function),
  );
  expect(
    screen.queryByRole("option", { name: "nomic-embed-text:v1.5" }),
  ).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: "[1] Ruling.pdf · Page 2 · OCR" }),
  );
  expect(
    await screen.findByRole("region", { name: "Archive source passage" }),
  ).toBeVisible();
  expect(bridge.archiveSource).toHaveBeenCalledWith(source);
});

it("requires explicit consent after editing the exact shared copy", async () => {
  render(
    <ArchiveSharing
      archiveId="fixture-archive"
      sourceDraft={{
        archiveId: "fixture-archive",
        title: "Original title",
        text: "A private part and a public date.",
      }}
      clearSource={vi.fn()}
      onAccept={vi.fn()}
      {...controls()}
    />,
  );
  const approval = screen.getByRole("checkbox", {
    name: /approve this exact title and text/,
  });
  const button = screen.getByRole("button", { name: "Approve and share copy" });
  expect(button).toBeDisabled();
  fireEvent.click(approval);
  fireEvent.change(screen.getByLabelText("Shared text"), {
    target: { value: "The public hearing is Friday." },
  });
  expect(button).toBeDisabled();
  fireEvent.click(approval);
  fireEvent.click(button);
  await waitFor(() =>
    expect(bridge.approveArchivePassage).toHaveBeenCalledWith(
      "fixture-archive",
      "Original title",
      "The public hearing is Friday.",
    ),
  );
});
