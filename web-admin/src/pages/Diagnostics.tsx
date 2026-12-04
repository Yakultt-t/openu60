import { useCallback, useState } from 'react'
import { Activity, RefreshCw, FileText } from 'lucide-react'
import { api } from '../lib/api'
import { usePolledData } from '../lib/hooks'
import {
  Card,
  KV,
  Badge,
  Button,
  Input,
  Spinner,
  ErrorBox,
  PageHeader,
  toast,
} from '../components/ui'

type Status = {
  variant: string
  variant_label: string
  firmware: string
  agent_version: string
  sms: { encryption: string; label: string }
  ims: { registered: boolean | null; label: string }
  dns: { fallback_active: boolean; label: string }
  data_guard?: { enable: number | null; armed: boolean | null; blocking: string | null; label: string }
  usb?: unknown
}

type LogResp = { path: string; lines: string[]; filtered: boolean }

function imsTone(registered: boolean | null): 'green' | 'red' | 'slate' {
  if (registered === true) return 'green'
  if (registered === false) return 'red'
  return 'slate'
}

const FILTERS = ['[ims]', '[dns]', '[data-guard]', '[mms]', '[sms']

export default function DiagnosticsPage() {
  const { data, error, loading, refresh } = usePolledData<Status>(
    () => api.get<Status>('/api/diag/status'),
    5000,
  )

  const [filter, setFilter] = useState('')
  const [log, setLog] = useState<string[]>([])
  const [logLoading, setLogLoading] = useState(false)

  const loadLog = useCallback(async (f: string) => {
    setLogLoading(true)
    try {
      const r = await api.post<LogResp>('/api/diag/log', { lines: 400, filter: f })
      setLog(r.lines)
      if (r.lines.length === 0) toast('没有匹配的日志行', 'info')
    } catch (e: any) {
      toast(e.message ?? '读取日志失败', 'error')
    } finally {
      setLogLoading(false)
    }
  }, [])

  return (
    <div>
      <PageHeader
        title="诊断 / 调试"
        desc="固件版本、通话（IMS）、上网（DNS）和短信发送格式的实时状态，以及 agent 日志。排障先看这里。"
        extra={
          <Button onClick={refresh} icon={<RefreshCw size={15} />}>
            刷新
          </Button>
        }
      />

      {error && <ErrorBox error={error} onRetry={refresh} />}
      {!data && loading && <Spinner />}

      {data && (
        <div className="grid gap-4 md:grid-cols-2">
          <Card title="设备 / 版本" icon={<Activity size={16} />}>
            <KV
              k="固件版本"
              v={
                <span className="inline-flex items-center gap-2">
                  <Badge tone="brand">{data.variant_label}</Badge>
                </span>
              }
            />
            <KV k="固件串" v={data.firmware || '--'} mono />
            <KV k="agent 版本" v={data.agent_version} mono />
          </Card>

          <Card title="健康状态" icon={<Activity size={16} />}>
            <KV
              k="通话 · IMS 注册"
              v={<Badge tone={imsTone(data.ims.registered)}>{data.ims.label}</Badge>}
            />
            <KV
              k="上网 · DNS"
              v={
                <Badge tone={data.dns.fallback_active ? 'yellow' : 'slate'}>
                  {data.dns.label}
                </Badge>
              }
            />
            {data.data_guard && (
              <KV
                k="上网 · 蜂窝流量拦截"
                v={
                  <Badge tone={data.data_guard.blocking ? 'red' : 'slate'}>
                    {data.data_guard.label}
                  </Badge>
                }
              />
            )}
            <KV
              k="短信发送格式"
              v={
                <Badge tone={data.sms.encryption === 'field' ? 'blue' : 'green'}>
                  {data.sms.label}
                </Badge>
              }
            />
          </Card>
        </div>
      )}

      <Card title="agent 日志" icon={<FileText size={16} />} className="mt-4">
        <div className="mb-3 flex flex-wrap items-center gap-2">
          <Input
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder="过滤关键字，如 [ims]"
            className="max-w-[200px]"
          />
          <Button onClick={() => loadLog(filter)} icon={<RefreshCw size={15} />}>
            读取
          </Button>
          {FILTERS.map((f) => (
            <Button
              key={f}
              variant="ghost"
              onClick={() => {
                setFilter(f)
                loadLog(f)
              }}
            >
              {f}
            </Button>
          ))}
          <Button variant="ghost" onClick={() => { setFilter(''); loadLog('') }}>
            全部
          </Button>
        </div>
        {logLoading ? (
          <Spinner text="读取日志…" />
        ) : log.length === 0 ? (
          <p className="text-sm text-slate-500 dark:text-slate-400">
            点「读取」或某个过滤按钮查看日志尾部。
          </p>
        ) : (
          <pre className="max-h-[420px] overflow-auto rounded-lg bg-slate-900 p-3 text-[12px] leading-relaxed text-slate-200">
            {log.join('\n')}
          </pre>
        )}
      </Card>
    </div>
  )
}
