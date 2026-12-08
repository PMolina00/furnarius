export interface UserInfo {
  id: number;
  username: string;
  role: string;
}

export interface UserListItem {
  id: number;
  username: string;
  role: string;
  created_at: string;
  updated_at: string;
}

export interface LoginResponse {
  success: boolean;
  token: string;
  user: UserInfo;
}

export interface DockerInfo {
  connected: boolean;
  version?: string;
  api_version?: string;
  os?: string;
  arch?: string;
  error?: string;
}

export interface SystemInfo {
  host_arch: string;
  x86_emulation_supported: boolean;
  kernel_arch: string;
  os: string;
  docker: DockerInfo;
}

export interface HealthInfo {
  status: 'healthy' | 'degraded';
}

export interface PortMapping {
  port: number;
  protocol: string;
  description: string;
}

export interface EnvVariable {
  default: string;
  description: string;
  required: boolean;
  min_length?: number;
  secret: boolean;
  /** Present when the variable records acceptance of a third-party agreement (e.g. a game EULA) at this https URL. */
  agreement_url?: string;
}

export interface ResourceLimits {
  default_memory_mb: number;
  min_memory_mb: number;
  cpu_shares: number;
  pids_limit: number;
}

export type ExtraCapability = 'NET_BIND_SERVICE' | 'AUDIT_WRITE' | 'SYS_CHROOT';

export interface TemplateSecurity {
  extra_capabilities: ExtraCapability[];
}

export interface EmulationConfig {
  required_on_arm64: boolean;
  layer: string;
  tso_enabled: boolean;
  rootfs_path?: string;
}

export interface GameTemplate {
  id: string;
  name: string;
  description: string;
  category?: string;
  architecture_native: string;
  images: {
    amd64: string;
    arm64?: string;
  };
  emulation?: EmulationConfig;
  ports: PortMapping[];
  environment: Record<string, EnvVariable>;
  resources: ResourceLimits;
  security: TemplateSecurity;
}

export interface ResolvedTemplateView {
  template: GameTemplate;
  active_docker_image: string;
  is_emulated: boolean;
  emulation_layer?: string;
  tso_weakened: boolean;
}

export interface PublishedPort {
  host_port: number;
  container_port: number;
  protocol: 'tcp' | 'udp';
}

export interface GameServer {
  id: number;
  uuid: string;
  name: string;
  template_id: string;
  container_id?: string;
  status: string;
  exit_code: number | null;
  port: number;
  ports: PublishedPort[];
  memory_mb: number;
  cpu_shares: number;
  /** `null` marks a secret value the server never returns. */
  environment: Record<string, string | null>;
  created_at: string;
  updated_at: string;
  docker_status?: string;
  running: boolean;
  is_emulated: boolean;
  emulation_layer?: string;
}

export interface UpdateResourcesPayload {
  memory_mb?: number;
  cpu_shares?: number;
}

export interface CreateServerPayload {
  name: string;
  template_id: string;
  port?: number;
  memory_mb?: number;
  cpu_shares?: number;
  environment?: Record<string, string>;
}

export interface ConsoleTicket {
  ticket: string;
  expires_in: number;
}
