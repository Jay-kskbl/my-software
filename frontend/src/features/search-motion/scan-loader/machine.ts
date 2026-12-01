// 扫描加载动画的状态机（指南 §6.1），纯函数，不碰 DOM，单元测试直接测它。
//
// idle ──start──▶ scanning (round=1)
//                    ├─complete (round=1, !immediate)──▶ scanning (resultReady=true) ──roundEnd──▶ summarizing ──▶ done
//                    ├─complete (round>1 或 immediate)──▶ summarizing ──▶ done
//                    ├─roundEnd (resultReady=false)──▶ scanning (round+1)
//                    ├─error──▶ error
//                    └─cancel──▶ idle
//
// 关键规则（D61，2026-11-26 修订，取代 D60 的“结果一到就收拢”）：
// 保证至少完整播放 1 轮扫描动画后再收拢展示结果；第 1 轮未播完时结果先暂存（resultReady），
// 等本轮结束（roundEnd）再收拢。进入第 2 轮及以后（第 1 轮已播完），或开启减少动效（immediate）时，
// 结果一到就收拢，不再多等。

export type ScanPhase = 'idle' | 'scanning' | 'summarizing' | 'done' | 'error'

export interface ScanState {
  phase: ScanPhase
  /** 第几轮扫描，从 1 开始；idle 时为 0 */
  round: number
  /** [D61 2026-11-26 新增] 结果是否已返回，正等待第 1 轮播完再收拢 */
  resultReady: boolean
}

export type ScanEvent =
  | { type: 'start' }
  /** [D61 2026-11-26 修改] 新增 immediate：减少动效等场景下不等待第 1 轮播完 */
  | { type: 'complete'; immediate?: boolean }
  | { type: 'roundEnd' }
  | { type: 'summarized' }
  | { type: 'error' }
  | { type: 'cancel' }

export const INITIAL_SCAN_STATE: ScanState = { phase: 'idle', round: 0, resultReady: false }

export function scanReducer(state: ScanState, event: ScanEvent): ScanState {
  switch (event.type) {
    case 'start':
      return { phase: 'scanning', round: 1, resultReady: false }
    case 'cancel':
      return INITIAL_SCAN_STATE
    case 'complete':
      // [D61 2026-11-26 修改] 原逻辑为直接进入 summarizing；现第 1 轮先标 resultReady，第 2 轮起或 immediate 才立即收拢
      if (state.phase !== 'scanning') return state
      if (event.immediate || state.round > 1) return { ...state, phase: 'summarizing', resultReady: false }
      return state.resultReady ? state : { ...state, resultReady: true }
    case 'roundEnd':
      // [D61 2026-11-26 修改] 本轮结束时若结果已就绪则转入 summarizing，否则继续下一轮
      if (state.phase !== 'scanning') return state
      if (state.resultReady) return { ...state, phase: 'summarizing', resultReady: false }
      return { ...state, round: state.round + 1 }
    case 'summarized':
      return state.phase === 'summarizing' ? { ...state, phase: 'done' } : state
    case 'error':
      // [D61 2026-11-26 修改] 结果已返回等待播完期间不再被迟到的 error 覆盖
      return state.phase === 'scanning' && !state.resultReady ? { ...state, phase: 'error' } : state
  }
}
