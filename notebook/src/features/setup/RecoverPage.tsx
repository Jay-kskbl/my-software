// 「需要口令来恢复数据访问」（plan §3.3.4、§6.5）：换机 / 重装系统 / 重置 Windows 密码后，
// 本机保护（DPAPI）解不开数据密钥。输入口令或恢复码 → 解开 → 用本机保护重新包裹 → 进入今日页。
import { useState } from "react";
import { api, errorText } from "../../lib/ipc";

export function RecoverPage({ hint, onDone }: { hint: string | null; onDone: () => void }) {
  const [kind, setKind] = useState<"password" | "recovery">("password");
  const [secret, setSecret] = useState("");
  const [showHint, setShowHint] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.recoverAccess(kind, secret);
      setSecret("");
      onDone();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="night-scope flex h-screen items-center justify-center bg-bg-0">
      <div className="card w-[400px] p-8">
        <h1 className="font-disp text-xl font-light">需要口令来恢复数据访问</h1>
        <p className="mt-3 text-sm text-ink-2">
          这台电脑认不出这份日记了（换了电脑、重装了系统或重置了 Windows 密码时会这样）。输入你的口令或恢复码，之后就不必再输。
        </p>
        <div className="mt-5 flex gap-2 text-sm" role="tablist">
          <button role="tab" aria-selected={kind === "password"} className={kind === "password" ? "btn" : "btn-ghost"} onClick={() => setKind("password")}>
            口令
          </button>
          <button role="tab" aria-selected={kind === "recovery"} className={kind === "recovery" ? "btn" : "btn-ghost"} onClick={() => setKind("recovery")}>
            恢复码
          </button>
        </div>
        <input
          type={kind === "password" ? "password" : "text"}
          className="field mt-3"
          autoFocus
          placeholder={kind === "password" ? "口令" : "XXXXX-XXXXX-XXXXX-XXXXX-XXXXX"}
          value={secret}
          onChange={(e) => setSecret(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && !busy && void submit()}
        />
        {hint && kind === "password" && (
          <button className="btn-ghost mt-2 text-xs" onClick={() => setShowHint(!showHint)}>
            {showHint ? `提示：${hint}` : "显示提示语"}
          </button>
        )}
        {error && <p className="anim-shake mt-3 text-sm text-rose">{error}</p>}
        <p className="fine mt-4">口令和恢复码都没有时，往日无法恢复；备份同样需要口令才能打开。</p>
        <button className="btn-primary mt-6 w-full" disabled={busy || !secret} onClick={() => void submit()}>
          {busy ? "正在恢复……" : "恢复访问"}
        </button>
      </div>
    </div>
  );
}
