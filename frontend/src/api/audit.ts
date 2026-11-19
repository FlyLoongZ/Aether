import apiClient from './client'

export interface AuditLog {
  id: string
  event_type: string
  user_id?: number
  description: string
  ip_address?: string
  status_code?: number
  error_message?: string
  metadata?: Record<string, unknown>
  created_at: string
}

export interface PaginationMeta {
  total: number
  limit: number
  offset: number
  count: number
}

export interface AuditLogsResponse {
  items: AuditLog[]
  meta: PaginationMeta
  filters?: Record<string, unknown>
}

export interface AuditFilters {
  username?: string
  event_type?: string
  days?: number
  limit?: number
  offset?: number
}

function normalizeAuditResponse(data: Record<string, unknown>): AuditLogsResponse {
  const items: AuditLog[] = (data.items ?? data.logs ?? []) as AuditLog[]
  const meta: PaginationMeta = (data.meta as PaginationMeta) ?? {
    total: (data.total as number) ?? items.length,
    limit: (data.limit as number) ?? items.length,
    offset: (data.offset as number) ?? 0,
    count: (data.count as number) ?? items.length
  }

  return {
    items,
    meta,
    filters: data.filters as Record<string, unknown> | undefined
  }
}

export const auditApi = {
  // 获取所有审计日志 (管理员)
  async getAuditLogs(filters?: AuditFilters): Promise<AuditLogsResponse> {
    const response = await apiClient.get<Record<string, unknown>>('/api/admin/monitoring/audit-logs', { params: filters })
    return normalizeAuditResponse(response.data)
  }
}
