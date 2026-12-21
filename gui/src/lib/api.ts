// Typed Tauri commands. The token lives in the OS keyring and is never passed
// through the webview; every command loads it inside Rust.

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export type CheckState =
  | 'success'
  | 'failure'
  | 'pending'
  | 'expected'
  | 'neutral'
  | 'skipped'
  | 'unknown';

export interface DeviceAuthStartDto {
  user_code: string;
  verification_uri: string;
  expires_in: number;
  interval: number;
}

export interface DeviceAuthPollDto {
  complete: boolean;
  interval: number;
  account: AccountDto | null;
}

export interface CredentialStatusDto {
  kind: string;
  clientId?: string;
  expiresAt?: number;
  scopes: string[];
  repositories: string[];
  valid: boolean;
  error?: string;
}

export interface AccountDto {
  login: string;
  avatarUrl?: string;
}

/** GitHub Enterprise host profile (issue #52). `kind` is 'github.com' or
 * 'enterprise'; the backend rejects private/loopback hosts fail-closed. */
export interface HostProfileDto {
  kind: string;
  hostname: string;
  scheme: string;
}

export interface RepoDto {
  nameWithOwner: string;
  name: string;
  private: boolean;
  stars: number;
  updatedAt: string;
  defaultBranch: string;
  description: string | null;
}

/** One cursor page of repositories or pull requests (issue #47).
 * `endCursor` feeds the next request's `after` variable; `hasNextPage`
 * drives the Load more button and the loaded-count display. */
export interface RepoPageDto {
  items: RepoDto[];
  endCursor: string | null;
  hasNextPage: boolean;
}

export interface PrPageDto {
  items: PrDto[];
  endCursor: string | null;
  hasNextPage: boolean;
}

export interface LabelDto {
  name: string;
  color: string;
}

export type PrState = 'OPEN' | 'CLOSED' | 'MERGED';

export interface PrDto {
  number: number;
  title: string;
  author: string;
  draft: boolean;
  /** Lifecycle state from GitHub. `mergeable` describes clean-mergeability and
   * must never be used to infer whether a PR was merged (issue #46). */
  state: PrState;
  /** Set only for MERGED PRs. */
  mergedAt: string | null;
  additions: number;
  deletions: number;
  changedFiles: number;
  mergeable: boolean | null;
  labels: LabelDto[];
  checks: CheckState;
  createdAt: string;
  updatedAt: string;
  url: string;
  headRef: string | null;
  baseRef: string | null;
}

export interface CheckRunDto {
  name: string;
  kind: 'check' | 'status';
  state: CheckState;
  url: string | null;
}

export interface CheckSummaryDto {
  state: CheckState;
  total: number;
  succeeded: number;
  failed: number;
  pending: number;
  source: string;
}

export interface RunOutputDto {
  exitCode: number | null;
  stdout: string;
  stderr: string;
  stdoutTruncated?: boolean;
  stderrTruncated?: boolean;
}

export interface DryRunResultDto {
  raw: RunOutputDto;
  parsed: DryRunParsedDto | null;
}

export interface DryRunParsedDto {
  verdict?: string | null;
  blocking: number;
  advisory: number;
  waitingOn: string[];
  /** The review comment the engine would post (verbose dry-run only). */
  body?: string | null;
  findings: DryRunFindingDto[];
}

export interface DryRunFindingDto {
  ruleId: string;
  key?: string | null;
  check: string;
  title?: string | null;
  severity: string;
  detail?: string | null;
  path?: string | null;
  startLine?: number | null;
  endLine?: number | null;
  recommendation?: string | null;
  references: string[];
}
export interface EngineLogEvent {
  runId: string;
  stream: 'stdout' | 'stderr';
  text: string;
}

export interface EngineStatusEvent {
  runId: string;
  phase: 'starting' | 'running' | 'finished' | 'error' | 'warning' | 'cancelled';
  message: string;
  exitCode: number | null;
}

export interface LlmSettings {
  baseUrl: string;
  provider: string;
  reviewModel: string;
  smallModel: string;
  temperature: string;
}

const DEFAULT_LLM_SETTINGS: LlmSettings = {
  baseUrl: '',
  provider: '',
  reviewModel: '',
  smallModel: '',
  temperature: ''
};

const LLM_SETTINGS_KEY = 'apsis-console:llm-settings';

export function loadLlmSettings(): LlmSettings {
  try {
    if (typeof localStorage === 'undefined') return DEFAULT_LLM_SETTINGS;
    const raw = localStorage.getItem(LLM_SETTINGS_KEY);
    if (!raw) return DEFAULT_LLM_SETTINGS;
    const parsed = JSON.parse(raw) as Partial<LlmSettings>;
    return { ...DEFAULT_LLM_SETTINGS, ...parsed };
  } catch {
    return DEFAULT_LLM_SETTINGS;
  }
}

export function saveLlmSettings(settings: LlmSettings): void {
  try {
    localStorage.setItem(LLM_SETTINGS_KEY, JSON.stringify(settings));
  } catch {
    // Private mode / storage disabled; the values still work for this session.
  }
}

export interface PrDetailDto {
  number: number;
  title: string;
  body: string | null;
  author: string;
  draft: boolean;
  mergeable: boolean | null;
  mergeableState: string | null;
  additions: number;
  deletions: number;
  changedFiles: number;
  url: string;
  createdAt: string;
  updatedAt: string;
  labels: LabelDto[];
  headRef: string | null;
  baseRef: string | null;
  headSha: string;
  checks: CheckSummaryDto;
  checkRuns: CheckRunDto[];
}

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export const api = {
  hasToken: () => invoke<boolean>('has_token'),
  whoami: () => invoke<AccountDto>('whoami'),
  credentialStatus: () => invoke<CredentialStatusDto>('credential_status'),
  githubHost: () => invoke<HostProfileDto>('get_github_host'),
  setGithubHost: (input: string) => invoke<HostProfileDto>('set_github_host', { input }),
  resolveTrustedPolicy: (engine: string, sources: string[]) =>
    invoke<TrustedPolicyResult>('resolve_trusted_policy', { engine, sources }),
  saveToken: (token: string) => invoke<AccountDto>('save_token', { token }),
  startGithubAppLogin: (clientId: string) => invoke<DeviceAuthStartDto>('start_github_app_login', { clientId }),
  pollGithubAppLogin: () => invoke<DeviceAuthPollDto>('poll_github_app_login'),
  cancelGithubAppLogin: () => invoke<void>('cancel_github_app_login'),
  clearToken: () => invoke<void>('clear_token'),
  cancelEngine: (runId: string) => invoke<void>('cancel_engine_run_command', { runId }),
  saveLlmApiKey: (key: string) => invoke<void>('save_llm_api_key', { key }),
  hasLlmApiKey: () => invoke<boolean>('has_llm_api_key'),
  clearLlmApiKey: () => invoke<void>('clear_llm_api_key'),
  // Issue #47: cursor-paginated listings. Omitting `after` fetches the
  // same first page as before; passing an endCursor continues past it.
  reposPage: (first?: number, after?: string | null) =>
    invoke<RepoPageDto>('list_repos', { first: first ?? null, after: after ?? null }),
  prsPage: (owner: string, name: string, limit = 30, after?: string | null) =>
    invoke<PrPageDto>('list_prs', { owner, name, limit, after: after ?? null }),
  pr: (owner: string, name: string, number: number) =>
    invoke<PrDetailDto>('get_pr', { owner, name, number }),
  locateEngine: (engine: string) => invoke<string>('locate_engine', { engine }),
  openExternal: (url: string) => invoke<void>('open_external', { url }),
  dryRun: (
    repo: string,
    number: number,
    workspace: string | null,
    engine: string,
    engineArgs: string[],
    llm: LlmSettings,
    runId: string,
    force: boolean,
    freshModel: boolean,
    noLint: boolean
  ) => invoke<DryRunResultDto>('dry_run', { repo, number, workspace, engine, engineArgs, llm, runId, force, freshModel, noLint }),
  testLlmConnection: (
    engine: string,
    engineArgs: string[],
    llm: LlmSettings,
    runId: string
  ) => invoke<RunOutputDto>('test_llm_connection', { engine, engineArgs, llm, runId }),
  sweep: (
    repo: string,
    limit: number,
    workspace: string | null,
    engine: string,
    engineArgs: string[],
    llm: LlmSettings,
    runId: string
  ) => invoke<RunOutputDto>('sweep', { repo, limit, workspace, engine, engineArgs, llm, runId }),
  repoConfig: (
    engine: string,
    engineArgs: string[],
    repo: string,
    branch: string
  ) => invoke<RunOutputDto>('repo_config', { engine, engineArgs, repo, branch }),
  repoPins: (
    engine: string,
    engineArgs: string[],
    workspace: string | null
  ) => invoke<RunOutputDto>('repo_pins', { engine, engineArgs, workspace })
};

export function errorMessage(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object' && 'message' in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}

export function timeAgo(iso: string): string {
  const then = new Date(iso).getTime();
  if (!Number.isFinite(then)) return iso;
  const seconds = Math.max(1, Math.round((Date.now() - then) / 1000));
  const units: [number, string][] = [
    [31536000, 'y'],
    [2592000, 'mo'],
    [86400, 'd'],
    [3600, 'h'],
    [60, 'm']
  ];
  for (const [secondsInUnit, label] of units) {
    if (seconds >= secondsInUnit) {
      const value = Math.floor(seconds / secondsInUnit);
      return `${value}${label} ago`;
    }
  }
  return 'just now';
}
/** Resolved trusted-policy document from `apsis policy-resolve --json` (issue #49). */
export interface TrustedPolicyResult {
  version?: number | string;
  effective?: { settings?: Record<string, unknown>; constraints?: Record<string, unknown> };
  sources?: unknown[];
  constraints_applied?: boolean;
}
