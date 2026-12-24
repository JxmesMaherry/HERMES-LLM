import { invoke, Channel, isTauri } from "@tauri-apps/api/core";
import type {
  VaultStatus,
  Config,
  ArchiveStatus,
  BackupSetupStatus,
  TailscaleSetupStatus,
  ArchiveReport,
  ArchiveVerification,
  ArchiveConversationPage,
  ArchiveConversation,
  ConversationImportReport,
  ConversationProvider,
  ArchiveMemoryPage,
  ArchiveMemory,
  ArchiveSourceRef,
  ArchiveSourceView,
  MemoryDraft,
  SharingStatus,
  SuggestionDecision,
  Health,
  Model,
  Knowledge,
  Preview,
  SyncResult,
  SyncState,
  Conversation,
  Message,
  StreamEvent,
} from "./types";
const call = <T>(command: string, args?: Record<string, unknown>) => {
  if (!isTauri())
    return Promise.reject(
      new Error(
        "Open the Anamnesis desktop app with npm run desktop. Native services are unavailable in a browser.",
      ),
    );
  return invoke<T>(command, args);
};
export const bridge = {
  unlock: (password: string) => call<void>("unlock_credentials", { password }),
  credentialStatus: () => call<VaultStatus>("credential_status"),
  createCredentials: (password: string, confirmation: string, reset: boolean) =>
    call<void>("create_credentials", { password, confirmation, reset }),
  recoveryAccounts: () =>
    call<{ accounts: { id: string; name: string; email: string }[] }>(
      "recovery_accounts",
    ),
  resetLocalAccount: (
    email: string,
    password: string,
    confirmation: string,
    confirmed: boolean,
  ) =>
    call<void>("reset_local_account", {
      email,
      password,
      confirmation,
      confirmed,
    }),
  config: () => call<Config>("get_config"),
  archiveStatus: () => call<ArchiveStatus>("archive_status"),
  backupSetupStatus: () =>
    call<BackupSetupStatus | null>("setup_backup_status"),
  setupBackup: (existing: boolean) =>
    call<BackupSetupStatus | null>("setup_backup", { existing }),
  resumeBackup: () => call<BackupSetupStatus | null>("setup_resume_backup"),
  exportRecoveryKey: () => call<boolean>("setup_export_key"),
  restoreArchive: () => call<ArchiveStatus | null>("setup_restore_archive"),
  tailscaleSetupStatus: () =>
    call<TailscaleSetupStatus>("setup_tailscale_status"),
  enableTailscale: (model: string, owner: string) =>
    call<string>("setup_enable_tailscale", { model, owner }),
  archiveSharing: (archiveId: string) =>
    call<SharingStatus>("archive_sharing", { archiveId }),
  prepareArchiveSharing: (archiveId: string) =>
    call<void>("prepare_archive_sharing", { archiveId }),
  approveArchivePassage: (archiveId: string, title: string, text: string) =>
    call<void>("approve_archive_passage", { archiveId, title, text }),
  revokeArchivePassage: (archiveId: string, id: string) =>
    call<void>("revoke_archive_passage", { archiveId, id }),
  resolveArchiveSuggestion: (
    archiveId: string,
    id: string,
    decision: SuggestionDecision,
  ) => call<void>("resolve_archive_suggestion", { archiveId, id, decision }),
  chooseArchive: (create: boolean) =>
    call<ArchiveStatus | null>("choose_archive", { create }),
  importArchiveFiles: () => call<ArchiveReport | null>("import_archive_files"),
  verifyArchive: () => call<ArchiveVerification>("verify_archive"),
  importArchiveConversations: (provider: ConversationProvider) =>
    call<ConversationImportReport | null>("import_archive_conversations", {
      provider,
    }),
  archiveConversations: (page: number) =>
    call<ArchiveConversationPage>("list_archive_conversations", { page }),
  archiveConversation: (id: string) =>
    call<ArchiveConversation>("read_archive_conversation", { id }),
  archiveMemories: (query: string, page: number) =>
    call<ArchiveMemoryPage>("list_archive_memories", { query, page }),
  archiveMemory: (id: string) =>
    call<ArchiveMemory>("read_archive_memory", { id }),
  saveArchiveMemory: (draft: MemoryDraft) =>
    call<string>("save_archive_memory", { draft }),
  deleteArchiveMemory: (id: string, expectedRevision: number) =>
    call<void>("delete_archive_memory", { id, expectedRevision }),
  save: (settings: Config) => call<Config>("save_config", { settings }),
  health: () => call<Health>("health"),
  backend: (action: string) => call<string>("backend_action", { action }),
  open: (target: string) => call<void>("open_target", { target }),
  auth: (email: string, password: string, create: boolean) =>
    call<void>("authenticate", { email, password, create }),
  signOut: () => call<void>("sign_out"),
  models: async () => (await call<{ models: Model[] }>("list_models")).models,
  pull: (
    model: string,
    update: (progress: {
      status?: string;
      completed?: number;
      total?: number;
    }) => void,
  ) => {
    const progress = new Channel<{
      status?: string;
      completed?: number;
      total?: number;
    }>();
    progress.onmessage = update;
    return call<void>("pull_model", { model, progress });
  },
  folder: () => call<Config>("choose_folder"),
  knowledge: async () =>
    (await call<{ items: Knowledge[] }>("list_knowledge")).items,
  createKnowledge: (name: string) =>
    call<Knowledge>("create_knowledge", { name }),
  preview: () => call<Preview>("preview_sync"),
  sync: (
    previewId: string,
    confirmDeletions: boolean,
    update: (p: { done: number; total: number; filename: string }) => void,
  ) => {
    const progress = new Channel<{
      done: number;
      total: number;
      filename: string;
    }>();
    progress.onmessage = update;
    return call<SyncResult>("apply_sync", {
      previewId,
      confirmDeletions,
      progress,
    });
  },
  lastSync: () => call<SyncState>("last_sync"),
  history: () => call<Conversation[]>("load_history"),
  saveHistory: (conversations: Conversation[]) =>
    call<void>("save_history", { conversations }),
  chat: (
    requestId: string,
    model: string,
    messages: Message[],
    useKnowledge: boolean,
    update: (event: StreamEvent) => void,
  ) => {
    const events = new Channel<StreamEvent>();
    events.onmessage = update;
    return call<void>("chat_send", {
      requestId,
      model,
      messages,
      useKnowledge,
      events,
    });
  },
  askArchive: (
    requestId: string,
    model: string,
    question: string,
    semantic: boolean,
    update: (event: StreamEvent) => void,
  ) => {
    const events = new Channel<StreamEvent>();
    events.onmessage = update;
    return call<void>("ask_archive", {
      requestId,
      model,
      question,
      semantic,
      events,
    });
  },
  archiveSource: (source: ArchiveSourceRef) =>
    call<ArchiveSourceView>("read_archive_source", { source }),
  openArchiveOriginal: (source: ArchiveSourceRef) =>
    call<void>("open_archive_original", { source }),
  cancel: (requestId: string) => call<void>("cancel_chat", { requestId }),
};
export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function singleFlight<T>(action: () => Promise<T>): () => Promise<T> {
  let pending: Promise<T> | null = null;
  return () => {
    if (pending) return pending;
    pending = action().finally(() => {
      pending = null;
    });
    return pending;
  };
}
