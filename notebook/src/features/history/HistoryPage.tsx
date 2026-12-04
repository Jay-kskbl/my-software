// 往日（plan §3.3.2、§5.4）：未解锁时内容区被「夜幕」覆盖（只盖内容区，侧栏与今日仍可用）。
// 夜幕卡片 344 px：徽标 + 「往日，已入夜」+ 诗句 + 口令框；失败晃动 + 退避；背景是通用装饰星点（不含任何真实日期 / 条数）。
// 解锁后：本轮先提供「按日期查看」；月历、年度星图、补记任意日期在 M3 按原型实现。
import { useEffect, useMemo, useState } from "react";
import { api, errorText } from "../../lib/ipc";
import { hhmm, isoDay, monthDay, parseDay, weekday } from "../../lib/format";
import type { Entry } from "../../lib/types";

export function HistoryPage({ unlocked }: { unlocked: boolean }) {
  // 「有人试过解锁」提示（plan §5.4）：解锁成功后夜幕会立即卸载，所以提示由本层持有，
  // 解锁后在 DayViewer 顶部显示；用户可关闭，重新上锁时清空。
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    if (!unlocked) setNotice(null);
  }, [unlocked]);

  return (
    <div className="night-scope min-h-full bg-bg-0">
      {unlocked ? <DayViewer notice={notice} onDismissNotice={() => setNotice(null)} /> : <Veil onUnlocked={setNotice} />}
    </div>
  );
}

function Veil({ onUnlocked }: { onUnlocked: (notice: string | null) => void }) {
  const [pw, setPw] = useState("");
  const [msg, setMsg] = useState<string | null>(null);
  const [shake, setShake] = useState(0);
  const [waitUntil, setWaitUntil] = useState<number | null>(null);
  const [hint, setHint] = useState<string | null>(null);
  const [showHint, setShowHint] = useState(false);
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(Date.now());

  useEffect(() => {
    api.passwordHint().then(setHint).catch(() => undefined);
  }, []);

  useEffect(() => {
    if (!waitUntil) return;
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [waitUntil]);

  // 装饰星点：固定伪随机，不含任何真实数据
  const stars = useMemo(
    () => Array.from({ length: 14 }, (_, i) => ({ x: (i * 37) % 100, y: (i * 53) % 70, d: (i % 5) + 3 })),
    [],
  );

  const waiting = waitUntil !== null && now < waitUntil;

  const submit = async () => {
    if (!pw || busy || waiting) return;
    setBusy(true);
    try {
      const r = await api.unlockPassword(pw);
      setPw("");
      if (r.result === "unlocked") {
        setMsg(null);
        onUnlocked(r.recent_failures.length ? `有人在 ${hhmm(r.recent_failures[0])} 试过解锁 ${r.recent_failures.length} 次` : null);
      } else if (r.result === "wrong") {
        setMsg(`口令不对，再想想？（还可尝试 ${r.remaining} 次）`);
        setShake((s) => s + 1);
      } else {
        setWaitUntil(r.until_ms);
        setNow(Date.now());
        setMsg(null);
        setShake((s) => s + 1);
      }
    } catch (e) {
      setMsg(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="relative flex min-h-screen items-center justify-center overflow-hidden">
      <svg className="pointer-events-none absolute inset-0 h-full w-full" aria-hidden>
        {stars.map((s, i) => (
          <circle key={i} cx={`${s.x}%`} cy={`${s.y}%`} r={1.2} fill="var(--star-3)" className="anim-twinkle" style={{ animationDuration: `${s.d}s` }} />
        ))}
      </svg>
      <div
        className="absolute inset-x-0 bottom-0 h-40"
        style={{ background: "linear-gradient(180deg, transparent, rgba(213,143,115,.18))" }}
        aria-hidden
      />
      <div key={shake} className={`card relative w-[344px] p-7 text-center ${shake ? "anim-shake" : ""}`}>
        <p className="font-disp text-xl font-light">往日，已入夜</p>
        <p className="fine mt-1">天似穹庐，笼盖四野</p>
        <input
          type="password"
          className="field mt-5 text-center"
          autoFocus
          placeholder="口令"
          value={pw}
          disabled={waiting}
          onChange={(e) => setPw(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && void submit()}
        />
        {waiting && waitUntil && <p className="mt-3 text-sm text-ink-2">请 {Math.ceil((waitUntil - now) / 1000)} 秒后再试</p>}
        {msg && <p className="mt-3 text-sm text-rose">{msg}</p>}
        <button className="btn-primary mt-4 w-full" disabled={!pw || busy || waiting} onClick={() => void submit()}>
          {busy ? "正在核对……" : "解锁往日"}
        </button>
        {hint && (
          <button className="btn-ghost mt-2 text-xs" onClick={() => setShowHint(!showHint)}>
            {showHint ? `提示：${hint}` : "忘记口令？看看提示语"}
          </button>
        )}
      </div>
    </div>
  );
}

function DayViewer({ notice, onDismissNotice }: { notice: string | null; onDismissNotice: () => void }) {
  const [yesterday, setYesterday] = useState<string | null>(null);
  const [day, setDay] = useState<string | null>(null);
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .openDayInfo()
      .then((i) => {
        const d = parseDay(i.open_day);
        d.setDate(d.getDate() - 1);
        setYesterday(isoDay(d));
        setDay((cur) => cur ?? isoDay(d));
      })
      .catch((e) => setError(errorText(e)));
  }, []);

  useEffect(() => {
    if (!day) return;
    setError(null);
    api
      .historyDay(day)
      .then(setEntries)
      .catch((e) => {
        setEntries(null);
        setError(errorText(e));
      });
  }, [day]);

  const chars = entries?.reduce((n, e) => n + e.char_count, 0) ?? 0;
  if (!day || !yesterday) return error ? <p className="p-10 text-sm text-rose">{error}</p> : null;

  return (
    <div className="mx-auto max-w-[720px] px-6 py-8">
      <div className="flex items-center gap-3">
        <h1 className="font-disp text-2xl font-light">
          {monthDay(day)} · {weekday(day)}
        </h1>
        <input type="date" className="field w-auto" value={day} max={yesterday} onChange={(e) => e.target.value && setDay(e.target.value)} />
        <button className="btn-ghost ml-auto" onClick={() => void api.lockHistory()}>
          锁定往日
        </button>
      </div>
      {notice && (
        <div role="status" className="mt-3 flex items-center gap-3 rounded-[10px] bg-rose-soft px-3 py-2 text-sm text-rose">
          <span>{notice}</span>
          <button className="btn-ghost ml-auto text-xs" aria-label="关闭提示" onClick={onDismissNotice}>
            知道了
          </button>
        </div>
      )}
      {entries && (
        <p className="fine mt-1 tabular">
          {entries.length} 条 · {chars} 字 · 已封存
        </p>
      )}
      {error && <p className="mt-4 text-sm text-rose">{error}</p>}
      <div className="card mt-5 p-6">
        {entries && entries.length === 0 && <p className="text-ink-3">这一天没有记录。</p>}
        <ol className="flex flex-col gap-4">
          {entries?.map((e) => (
            <li key={e.id} className="grid grid-cols-[48px_1fr] gap-3">
              <time className="fine tabular pt-1.5 text-right">{hhmm(e.created_at)}</time>
              {e.decrypt_failed ? (
                <p className="pt-1 text-sm text-rose" role="alert">
                  解密失败（密钥不符或数据被改动）
                </p>
              ) : (
                <p className="text-body whitespace-pre-wrap break-words">{e.text}</p>
              )}
            </li>
          ))}
        </ol>
      </div>
    </div>
  );
}
