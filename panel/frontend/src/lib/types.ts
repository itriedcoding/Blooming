export interface ApiList<T> {
  data: T[];
  meta: { total: number; page: number; per_page: number; pages: number };
}

export interface ApiData<T> {
  data: T;
}

export type Permissions = Record<string, boolean>;

export interface User {
  id: string;
  uuid: string;
  username: string;
  email: string;
  name_first: string;
  name_last: string;
  is_admin: boolean;
  root_admin: boolean;
  suspended: boolean;
  server_limit: number;
  memory_limit_mb: number | null;
  disk_limit_mb: number | null;
  cpu_limit: number | null;
  created_at: string;
  updated_at: string;
  server_count?: number;
  name?: string;
}

export interface SessionInfo {
  id: string;
  ip: string;
  user_agent: string;
  created_at: string;
  expires_at: string;
  current: boolean;
}

export interface ApiKey {
  id: string;
  user_id: string;
  name: string;
  key_type: string;
  identifier: string;
  permissions: unknown;
  allowed_ips: string[];
  last_used_at: string | null;
  expires_at: string | null;
  created_at: string;
}

export interface AuthMe {
  user: User;
  permissions: { admin: boolean; root_admin: boolean };
  servers: number;
  panel: { name: string; maintenance: boolean; version?: string };
}

export interface LoginResult {
  user: User;
  permissions: { admin: boolean; root_admin: boolean };
}

export interface NodeRef {
  id: string;
  name: string;
  location: string;
  maintenance: boolean;
  fqdn: string;
}

export interface AllocationRef {
  id: string;
  ip: string;
  port: number;
  alias: string | null;
  primary?: boolean;
}

export interface ServerSummary {
  id: string;
  uuid: string;
  uuid_short: string;
  name: string;
  description: string;
  status: string;
  suspended: boolean;
  install_status: "pending" | "installing" | "success" | "failed" | string;
  node: NodeRef;
  egg: { id: string; name: string; description?: string; author?: string; docker_images?: Record<string, string> };
  owner: { id: string; username: string; email?: string };
  limits: {
    memory_mb: number;
    swap_mb: number;
    disk_mb: number;
    cpu_percent: number;
    io_weight: number;
    pids_limit: number;
  };
  feature_limits: { backups: number };
  allocation: AllocationRef;
  created_at: string;
  last_started_at: string | null;
}

export interface ServerVariable {
  id: string;
  env_variable: string;
  name: string;
  description: string;
  value: string;
  default_value: string;
  user_viewable: boolean;
  user_editable: boolean;
  rules: string;
  field_type?: string | null;
}

export interface Subuser {
  id: string;
  user_id: string;
  username: string;
  email: string;
  name_first: string;
  name_last: string;
  permissions: string[];
  created_at: string;
}

export interface SftpInfo {
  host: string;
  port: number;
  username: string;
  note: string;
}

export interface ServerDetail extends ServerSummary {
  permissions: string[];
  startup: string;
  image: string;
  install_log: string;
  container_id?: string | null;
  transfer_status?: string | null;
  variables: ServerVariable[];
  allocations: AllocationRef[];
  sftp: SftpInfo;
}

export interface Utilization {
  state: string;
  cpu_percent: number;
  memory_bytes: number;
  memory_limit_bytes: number;
  disk_bytes: number;
  network_rx_bytes: number;
  network_tx_bytes: number;
  uptime_seconds: number;
  container_id?: string | null;
}

export interface NodeUsage {
  servers: number;
  used_memory_mb: number;
  used_disk_mb: number;
  allocations_total: number;
  allocations_used: number;
}

export interface Node {
  id: string;
  name: string;
  description: string;
  location: string;
  fqdn: string;
  scheme: string;
  port: number;
  daemon_url: string;
  verify_tls: boolean;
  fingerprint: string | null;
  memory_mb: number;
  disk_mb: number;
  cpu_cores: number;
  maintenance: boolean;
  daemon_version: string | null;
  last_seen_at: string | null;
  online: boolean;
  status: string;
  created_at: string;
  usage: NodeUsage | null;
  server_count?: number;
}

export interface Allocation {
  id: string;
  ip: string;
  port: number;
  alias: string | null;
  server_id: string | null;
  server_name?: string | null;
  server_uuid?: string | null;
  created_at: string;
}

export interface NodeSystem {
  version: string;
  docker_version: string;
  hostname: string;
  os: string;
  kernel: string;
  cpu_cores: number;
  memory_bytes: number;
  disk_bytes: number;
  disk_free_bytes: number;
  servers: number;
  uptime_seconds: number;
  cgroups_v2: boolean;
}

export interface InstallDetails {
  node_id: string;
  daemon_url: string;
  config_toml: string;
  config_path: string;
  install_command: string;
  sftp_port: number;
  note: string;
}

export interface EggVariable {
  name: string;
  description: string;
  env_variable: string;
  default_value: string;
  user_viewable: boolean;
  user_editable: boolean;
  rules: string;
  field_type?: string | null;
  [key: string]: unknown;
}

export interface EggSummary {
  id: string;
  uuid: string;
  name: string;
  description: string;
  author: string;
  category: string | null;
  category_id: string | null;
  collection: string | null;
  collection_id: string | null;
  docker_images: Record<string, string>;
  features: string[];
  startup: string;
  variable_count: number;
  server_count: number;
  source: string;
  source_url: string | null;
  created_at: string;
  updated_at: string;
}

export interface EggDetail {
  id: string;
  uuid: string;
  name: string;
  description: string;
  author: string;
  category_id: string | null;
  category: EggCategory | null;
  collection_id: string | null;
  collection: EggCollection | null;
  features: string[];
  docker_images: Record<string, string>;
  file_denylist: string[];
  startup: string;
  config: EggConfig;
  scripts: EggScripts;
  variables: EggVariable[];
  meta: Record<string, unknown>;
  raw: Record<string, unknown>;
  source: string;
  source_url: string | null;
  server_count: number;
  created_at: string;
  updated_at: string;
}

export interface EggConfig {
  files?: Record<string, { parser?: string; find?: Record<string, string> }>;
  startup?: { done?: string | string[] };
  stop?: string;
  logs?: Record<string, unknown>;
  [key: string]: unknown;
}

export interface EggScripts {
  installation?: { script?: string; container?: string; entrypoint?: string };
  [key: string]: unknown;
}

export interface EggCategory {
  id: string;
  name: string;
  description: string;
  created_at: string;
  eggs?: number;
}

export interface EggCollection {
  id: string;
  name: string;
  description: string;
  source_url: string | null;
  created_at: string;
  eggs?: number;
}

export interface ImportedEgg {
  id: string;
  name: string;
  uuid: string;
  author: string;
  category_id: string | null;
  variables: number;
  docker_images: Record<string, string>;
}

export interface ImportResult {
  imported: ImportedEgg[];
  duplicates: { name: string; existing_id: string; existing_name: string }[];
  failed: { name: string | null; errors: string[] }[];
  warnings: { name: string; warnings: string[] }[];
}

export interface FileEntry {
  name: string;
  size: number;
  directory: boolean;
  mode: string;
  modified_at: string;
  mimetype?: string;
}

export interface Backup {
  id: string;
  uuid: string;
  server_id: string;
  name: string;
  bytes: number;
  checksum: string;
  status: string;
  error: string;
  created_at: string;
  completed_at: string | null;
}

export interface ScheduleTask {
  id: string;
  action: string;
  payload: string;
  time_offset: number;
  sequence: number;
}

export interface Schedule {
  id: string;
  name: string;
  cron: {
    minute: string;
    hour: string;
    day_of_month: string;
    month: string;
    day_of_week: string;
  };
  active: boolean;
  only_online: boolean;
  next_run_at: string | null;
  last_run_at: string | null;
  created_at: string;
  tasks: ScheduleTask[];
}

export interface Activity {
  id: number;
  event: string;
  metadata: Record<string, unknown>;
  ip: string;
  created_at: string;
  username: string | null;
}

export interface AuditEntry {
  id: number;
  actor_id: string | null;
  actor_name: string;
  event: string;
  target_type: string;
  target_id: string;
  metadata: Record<string, unknown>;
  ip: string;
  created_at: string;
}

export interface UpdateStatus {
  state: string;
  running_version: string;
  current_version: string;
  latest_version: string | null;
  available: boolean;
  supported: boolean;
  auto: boolean;
  mode?: string;
  message: string;
  error?: string;
  release_url?: string | null;
  checked_at?: string | null;
  updated_at?: string | null;
}

export interface BulkPowerResult {
  action: string;
  requested: number;
  succeeded: { uuid: string; name: string; status: string }[];
  failed: { uuid: string; name?: string; error: string }[];
}

export interface AdminStats {
  counts: {
    users: number;
    servers: number;
    nodes: number;
    eggs: number;
    allocations_total: number;
    allocations_used: number;
  };
  allocated: { memory_mb: number; disk_mb: number; backup_bytes: number };
  status: Record<string, number>;
  nodes: {
    id: string;
    name: string;
    fqdn: string;
    memory_mb: number;
    disk_mb: number;
    cpu_cores: number;
    maintenance: boolean;
    servers: number;
    used_memory_mb: number;
    used_disk_mb: number;
    allocations_total: number;
    allocations_used: number;
  }[];
  recent_activity: {
    id: number;
    event: string;
    server: string;
    metadata: Record<string, unknown>;
    created_at: string;
  }[];
  system: { version: string; uptime_seconds: number; redis: boolean; panel_url: string };
}

export interface AccountInfo {
  user: User;
  usage: { servers: number; memory_mb: number; disk_mb: number; api_keys: number };
  limits: { servers: number; memory_mb: number | null; disk_mb: number | null; cpu: number | null };
}

export interface StartupData {
  startup: string;
  image: string;
  egg: { id: string; name: string };
  docker_images: Record<string, string>;
  variables: ServerVariable[];
}

export interface AssignedAllocations {
  assigned: AllocationRef[];
  available: AllocationRef[];
}

export interface SettingsData {
  panel_name?: string;
  maintenance_mode?: boolean;
  maintenance_message?: string;
  allow_registration?: boolean;
  default_server_limit?: number;
  sftp_port?: number;
  [key: string]: unknown;
}
