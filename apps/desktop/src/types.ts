export interface Config {
  port: number;
  model: string;
  folder: string | null;
  knowledge_id: string | null;
  theme: "dark" | "light";
  setup_complete: boolean;
  archive_setup_seen?: boolean;
  allow_downloads: boolean;
  max_file_mb: number;
}
export interface ServiceStatus {
  state: string;
  detail: string;
}
export interface Health {
  docker: ServiceStatus;
  ollama: ServiceStatus;
  backend: ServiceStatus;
  folder: ServiceStatus;
  authenticated: boolean;
  credentials_unlocked: boolean;
  data_dir: string;
}
export interface Model {
  name: string;
  size: number;
}
export interface Knowledge {
  id: string;
  name: string;
  write_access?: boolean;
}
export interface Preview {
  id: string;
  added: number;
  modified: number;
  unchanged: number;
  skipped: number;
  deletions: string[];
  scanned: number;
}
export interface SyncResult {
  added: number;
  modified: number;
  unchanged: number;
  skipped: number;
  failed: number;
  deleted: number;
  retained: number;
  errors: string[];
  completed_at: number;
  folder: string;
  knowledge_id: string;
}
export interface SyncState {
  attempt: SyncResult | null;
  success: SyncResult | null;
}
export interface Message {
  role: "user" | "assistant";
  content: string;
}
export interface Conversation {
  id: string;
  title: string;
  messages: Message[];
  model: string;
  updated: number;
}
export interface ArchiveSourceRef {
  archive_id: string;
  kind: "document" | "conversation" | "memory";
  id: string;
  part: number;
  chunk: number;
}

export interface ArchiveCitation {
  source: ArchiveSourceRef;
  title: string;
  location: string;
  excerpt: string;
}

export interface ArchiveSourceView {
  title: string;
  location: string;
  text: string;
  can_open_original: boolean;
}

export interface StreamEvent {
  archive_sources?: ArchiveCitation[];
  archive_incomplete?: number;
  archive_progress?: string;
  archive_semantic_passages?: number | null;
  archive_total_passages?: number;
  archive_semantic_unavailable?: boolean;
  choices?: { delta?: { content?: string } }[];
  sources?: { source?: { name?: string }; metadata?: { name?: string }[] }[];
  error?: unknown;
}
export type Page =
  | "dashboard"
  | "chat"
  | "knowledge"
  | "archive"
  | "settings"
  | "setup"
  | "archive-setup";

export interface BackupSetupStatus {
  repository: string;
  scheduled: boolean;
  last_success: number | null;
  last_error: string | null;
}

export type TailscaleSetupStatus =
  | { state: "missing" | "disconnected" }
  | {
      state: "connected";
      hostname: string;
      owner: string;
      https_ready: boolean;
      url: string | null;
    };

export interface VaultStatus {
  exists: boolean;
  unlocked: boolean;
}

interface ArchiveLocation {
  path: string;
  id: string;
}

export type ArchiveStatus =
  | { state: "unconfigured" }
  | { state: "unavailable"; location: ArchiveLocation; detail: string }
  | {
      state: "ready";
      location: ArchiveLocation;
      summary: {
        documents: number;
        bytes: number;
        recent: { id: string; filename: string }[];
      };
    };

export interface ArchiveReport {
  added: number;
  unchanged: number;
  failed: number;
  issues: string[];
}

export interface ArchiveVerification {
  checked: number;
  failed: number;
  issues: string[];
}

export type ConversationProvider = "chatgpt" | "claude";

export interface ConversationImportReport {
  added: number;
  unchanged: number;
  failed: number;
  issues: string[];
}

export interface ArchiveConversationPage {
  total: number;
  entries: {
    id: string;
    title: string;
    provider: ConversationProvider;
    messages: number;
    imported_at: number;
  }[];
}

export interface ArchiveConversation {
  provider: ConversationProvider;
  source_id: string;
  title: string;
  created_at: number | string | null;
  messages: {
    role: "user" | "assistant";
    text: string;
    created_at: number | string | null;
  }[];
  transcript_note: string | null;
}

export interface MemoryRevision {
  title: string;
  text: string;
  saved_at: number;
}

export interface MemorySource {
  snapshot_id: string;
  title: string;
  provider: ConversationProvider;
}

export interface ArchiveMemory {
  id: string;
  source: MemorySource | null;
  revisions: MemoryRevision[];
}

export type MemoryDraft =
  | { mode: "create"; title: string; text: string; source_id: string | null }
  | {
      mode: "edit";
      id: string;
      expected_revision: number;
      title: string;
      text: string;
    };

export interface ArchiveMemoryPage {
  total: number;
  entries: { id: string; title: string; saved_at: number; revisions: number }[];
}

export interface SharingDraft {
  archiveId: string;
  title: string;
  text: string;
}

export interface ApprovedPassage {
  id: string;
  title: string;
  text: string;
}

export interface MemorySuggestion extends ApprovedPassage {
  submitted_by: string;
  submitted_at: number;
  approved_source_ids: string[];
}

export interface SharingStatus {
  directory: string | null;
  approved: ApprovedPassage[];
  suggestions: MemorySuggestion[];
  unreadable: number;
}

export type SuggestionDecision =
  { action: "accept"; title: string; text: string } | { action: "dismiss" };
