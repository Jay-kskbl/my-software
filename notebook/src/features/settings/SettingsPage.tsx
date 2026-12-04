// 设置（plan §3.9）：本轮只接入引擎相关的设置（日期与提醒、回收站、自动落锁）。
// 外观、悬浮窗快捷键、PIN / 恢复码 / 改口令、备份目录与导入导出在 M4 / M5 实现。
import { useEffect, useState } from "react";
import { api, errorText } from "../../lib/ipc";
import type { EngineConfig } from "../../lib/types";

/** 后端 NaiveTime 序列化为 "HH:MM:SS"，输入框用 "HH:MM"。 */
const toHm = (t: string) => t.slice(0, 5);
const fromHm = (t: string) => (t.length === 5 ? `${t}:00` : t);

export function SettingsPage() {
  const [cfg, setCfg] = useState<EngineConfig | null>(null);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .settingsGet()
      .then(setCfg)
      .catch((e) => setError(errorText(e)));
  }, []);

  if (!cfg) return error ? <p className="p-10 text-rose">{error}</p> : null;

  const set = <K extends keyof EngineConfig>(k: K, v: EngineConfig[K]) => {
    setSaved(false);
    setCfg({ ...cfg, [k]: v });
  };

  const save = async () => {
    try {
      await api.settingsSet(cfg);
      setSaved(true);
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <div className="mx-auto max-w-[640px] px-6 py-8">
      <h1 className="font-disp text-2xl font-light">设置</h1>

      <section className="card mt-6 flex flex-col gap-4 p-6">
        <h2 className="text-label text-ink-3">日期与提醒</h2>
        <label className="flex items-center justify-between gap-4">
          新的一天从几点开始
          <select className="field w-28" value={cfg.day_rollover_hour} onChange={(e) => set("day_rollover_hour", Number(e.target.value))}>
            {[0, 1, 2, 3, 4, 5, 6].map((h) => (
              <option key={h} value={h}>
                {String(h).padStart(2, "0")}:00
              </option>
            ))}
          </select>
        </label>
        <label className="flex items-center justify-between gap-4">
          昨日漏记提醒
          <input type="checkbox" checked={cfg.reminders_on} onChange={(e) => set("reminders_on", e.target.checked)} />
        </label>
        <label className="flex items-center justify-between gap-4">
          午间提醒
          <input type="time" className="field w-32" value={toHm(cfg.noon_time)} onChange={(e) => set("noon_time", fromHm(e.target.value))} />
        </label>
        <label className="flex items-center justify-between gap-4">
          晚间提醒
          <input type="time" className="field w-32" value={toHm(cfg.evening_time)} onChange={(e) => set("evening_time", fromHm(e.target.value))} />
        </label>
        <label className="flex items-center justify-between gap-4">
          待办到点提醒
          <input type="checkbox" checked={cfg.todo_reminders_on} onChange={(e) => set("todo_reminders_on", e.target.checked)} />
        </label>
        <label className="flex items-center justify-between gap-4">
          仅日期的待办默认提醒时间
          <input
            type="time"
            className="field w-32"
            value={toHm(cfg.todo_default_remind_time)}
            onChange={(e) => set("todo_default_remind_time", fromHm(e.target.value))}
          />
        </label>
        <label className="flex items-center justify-between gap-4">
          回收站保留
          <select className="field w-28" value={cfg.trash_retention_days} onChange={(e) => set("trash_retention_days", Number(e.target.value))}>
            {[7, 30, 90].map((d) => (
              <option key={d} value={d}>
                {d} 天
              </option>
            ))}
          </select>
        </label>
      </section>

      <section className="card mt-4 flex flex-col gap-4 p-6">
        <h2 className="text-label text-ink-3">安全</h2>
        <label className="flex items-center justify-between gap-4">
          闲置多久自动锁定往日（分钟）
          <input
            type="number"
            min={1}
            max={1440}
            className="field w-28"
            value={cfg.auto_lock_minutes}
            onChange={(e) => set("auto_lock_minutes", Number(e.target.value))}
          />
        </label>
        <label className="flex items-center justify-between gap-4">
          录屏 / 截屏时隐藏窗口内容
          <input
            type="checkbox"
            checked={cfg.content_protected}
            onChange={(e) => set("content_protected", e.target.checked)}
          />
        </label>
        <p className="fine">时区变化：向西出差导致本地日期回退时，今日区保持原日期，直到本地日期追上；向东则正常推进。</p>
      </section>

      {error && <p className="mt-4 text-sm text-rose">{error}</p>}
      <div className="mt-6 flex items-center gap-3">
        <button className="btn-primary" onClick={() => void save()}>
          保存
        </button>
        {saved && <span className="fine">已保存</span>}
      </div>
    </div>
  );
}
