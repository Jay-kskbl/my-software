// 主窗口外壳（plan §5.2）：打开软件直达「今日」；侧栏 76 px（图标 + 文字）；底部锁状态按钮。
// 锁只在进入往日时出现，且只盖内容区；待办页不被夜幕覆盖。
// 搜索 / 归档在 M4 实现，届时加入侧栏。
import { useCallback, useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorText, onAccess, onNavigate } from "../../lib/ipc";
import { useTauriEvent, useTicker } from "../../lib/hooks";
import type { AppStatus } from "../../lib/types";
import { SetupPage } from "../../features/setup/SetupPage";
import { RecoverPage } from "../../features/setup/RecoverPage";
import { TodayPage } from "../../features/today/TodayPage";
import { TodoPage } from "../../features/todos/TodoPage";
import { HistoryPage } from "../../features/history/HistoryPage";
import { SettingsPage } from "../../features/settings/SettingsPage";

type Page = "today" | "todos" | "history" | "settings";

const NAV: { page: Page; label: string; icon: string }[] = [
  { page: "today", label: "今日", icon: "M4 17c2-5 4-7 8-7s6 2 8 7M12 10V4" },
  { page: "todos", label: "待办", icon: "M5 12l4 4 10-10" },
  { page: "history", label: "往日", icon: "M15 4a8 8 0 1 0 5 13A6.5 6.5 0 0 1 15 4z" },
  { page: "settings", label: "设置", icon: "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM4 12h2M18 12h2M12 4v2M12 18v2" },
];

function parseRoute(route: string | null): { page: Page; focusId: string | null } {
  if (!route) return { page: "today", focusId: null };
  const [p, id] = route.split("/");
  const page = (["today", "todos", "history", "settings"] as const).find((x) => x === p) ?? "today";
  return { page, focusId: id ?? null };
}

export function App() {
  const [status, setStatus] = useState<AppStatus | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);
  const [page, setPage] = useState<Page>("today");
  const [focusId, setFocusId] = useState<string | null>(null);
  const [unlocked, setUnlocked] = useState(false);
  const [lockAt, setLockAt] = useState<number | null>(null);
  const [badge, setBadge] = useState(0);
  const tick = useTicker(30_000);

  const loadStatus = useCallback(() => {
    api
      .appStatus()
      .then(setStatus)
      .catch((e) => setFatal(errorText(e)));
  }, []);

  useEffect(() => {
    loadStatus();
    api
      .mainTakeRoute()
      .then((r) => {
        if (!r) return;
        const { page, focusId } = parseRoute(r);
        setPage(page);
        setFocusId(focusId);
      })
      .catch(() => undefined);
  }, [loadStatus]);

  // 锁状态与侧栏角标
  useEffect(() => {
    if (status?.status !== "ready") return;
    api
      .openDayInfo()
      .then((i) => {
        setUnlocked(i.unlocked);
        setLockAt(i.lock_at_ms);
      })
      .catch(() => undefined);
    api
      .todoBadge()
      .then(setBadge)
      .catch(() => undefined);
  }, [status, tick, page, unlocked]);

  useTauriEvent(() => onAccess(setUnlocked), []);
  useTauriEvent(
    () =>
      onNavigate((r) => {
        const { page, focusId } = parseRoute(r);
        setPage(page);
        setFocusId(focusId);
      }),
    [],
  );

  if (fatal) {
    return (
      <div className="flex h-screen items-center justify-center bg-bg-0 p-6 text-ink-1">
        <div className="card w-[440px] p-8">
          <h1 className="font-disp text-xl font-light">无法打开日记数据</h1>
          <p className="mt-3 text-sm text-rose" role="alert">
            {fatal}
          </p>
          <div className="mt-6 flex justify-end">
            <button className="btn-primary" onClick={() => void getCurrentWindow().close()}>
              退出
            </button>
          </div>
        </div>
      </div>
    );
  }
  if (!status) return null;
  if (status.status === "needs_setup") return <SetupPage onDone={loadStatus} />;
  if (status.status === "needs_recovery") return <RecoverPage hint={status.hint} onDone={loadStatus} />;

  const lockLabel = unlocked
    ? lockAt
      ? `已解锁 ${Math.max(0, Math.ceil((lockAt - Date.now()) / 60000))} 分`
      : "已解锁"
    : "往日已锁";

  return (
    <div className="flex h-screen bg-bg-0 text-ink-1">
      <nav aria-label="主导航" className="flex w-[76px] shrink-0 flex-col items-center gap-1 border-r border-line bg-bg-0 py-4">
        {NAV.map((n) => (
          <button
            key={n.page}
            aria-current={page === n.page ? "page" : undefined}
            className={`relative flex w-[60px] flex-col items-center gap-1 rounded-[10px] py-2 text-xs ${
              page === n.page ? "bg-accent-soft text-ink-1" : "text-ink-3 hover:text-ink-1"
            }`}
            onClick={() => {
              setPage(n.page);
              setFocusId(null);
            }}
          >
            <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
              <path d={n.icon} />
            </svg>
            {n.label}
            {n.page === "todos" && badge > 0 && (
              <span className="absolute right-1 top-1 rounded-full bg-rose px-1 text-[10px] leading-4 text-bg-0" aria-label={`已逾期 ${badge} 项`}>
                {badge >= 10 ? "9+" : badge}
              </span>
            )}
          </button>
        ))}
        <button
          className="mt-auto flex w-[64px] flex-col items-center gap-1 rounded-[10px] py-2 text-[11px] text-moon hover:bg-accent-soft"
          title={unlocked ? "点击锁定往日" : "点击解锁往日"}
          onClick={() => {
            if (unlocked) void api.lockHistory();
            else setPage("history");
          }}
        >
          <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden>
            <rect x="5" y="11" width="14" height="9" rx="2" />
            <path d={unlocked ? "M8 11V8a4 4 0 0 1 7.5-2" : "M8 11V8a4 4 0 0 1 8 0v3"} />
          </svg>
          {lockLabel}
        </button>
      </nav>
      <main className="min-w-0 flex-1 overflow-auto">
        {page === "today" && <TodayPage />}
        {page === "todos" && <TodoPage focusId={focusId} unlocked={unlocked} onNeedUnlock={() => setPage("history")} />}
        {page === "history" && <HistoryPage unlocked={unlocked} />}
        {page === "settings" && <SettingsPage />}
      </main>
    </div>
  );
}
