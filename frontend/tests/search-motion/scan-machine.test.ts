// 扫描加载动画状态机（指南 §6.1；D61，2026-11-26 修订，取代 D60）：
// 保证至少播完第 1 轮再收拢；第 2 轮起或 immediate（减少动效）立即收拢。纯函数，不需要浏览器。
import { describe, expect, it } from 'vitest'

import { INITIAL_SCAN_STATE, scanReducer, type ScanEvent, type ScanState } from '../../src/features/search-motion/scan-loader/machine'

function run(...events: (ScanEvent['type'] | ScanEvent)[]): ScanState {
  return events.reduce<ScanState>(
    (state, event) => scanReducer(state, typeof event === 'string' ? ({ type: event } as ScanEvent) : event),
    INITIAL_SCAN_STATE,
  )
}

describe('扫描状态机', () => {
  it('start 进入第一轮扫描', () => {
    expect(run('start')).toEqual({ phase: 'scanning', round: 1, resultReady: false })
  })

  it('第 1 轮内结果提前返回：先标记 resultReady，等本轮结束再整理并完成', () => {
    expect(run('start', 'complete')).toEqual({ phase: 'scanning', round: 1, resultReady: true })
    expect(run('start', 'complete', 'roundEnd')).toEqual({ phase: 'summarizing', round: 1, resultReady: false })
    expect(run('start', 'complete', 'roundEnd', 'summarized').phase).toBe('done')
  })

  it('开启 immediate（如减少动效）时：第 1 轮内结果一到就立即进入整理', () => {
    expect(run('start', { type: 'complete', immediate: true })).toEqual({
      phase: 'summarizing',
      round: 1,
      resultReady: false,
    })
  })

  it('第 1 轮结束结果未到：进入第 2 轮；第 2 轮起结果一到立即整理', () => {
    expect(run('start', 'roundEnd', 'roundEnd')).toEqual({ phase: 'scanning', round: 3, resultReady: false })
    expect(run('start', 'roundEnd', 'complete')).toEqual({ phase: 'summarizing', round: 2, resultReady: false })
  })

  it('迟到的 roundEnd 不影响已经开始的整理', () => {
    expect(run('start', 'roundEnd', 'complete', 'roundEnd')).toEqual({
      phase: 'summarizing',
      round: 2,
      resultReady: false,
    })
  })

  it('等待收拢或整理中再来一次 complete：保持不变', () => {
    expect(run('start', 'complete', 'complete')).toEqual({ phase: 'scanning', round: 1, resultReady: true })
    expect(run('start', 'roundEnd', 'complete', 'complete')).toEqual({
      phase: 'summarizing',
      round: 2,
      resultReady: false,
    })
  })

  it('扫描中出错进入 error；结果已到等待播完、整理中或完成后的 error 被忽略', () => {
    expect(run('start', 'error').phase).toBe('error')
    expect(run('start', 'complete', 'error')).toEqual({ phase: 'scanning', round: 1, resultReady: true })
    expect(run('start', 'roundEnd', 'complete', 'error').phase).toBe('summarizing')
    expect(run('start', 'roundEnd', 'complete', 'summarized', 'error').phase).toBe('done')
  })

  it('cancel 从任何状态回到 idle', () => {
    for (const events of [
      ['start'],
      ['start', 'complete'],
      ['start', 'error'],
      ['start', 'roundEnd', 'complete'],
    ] as ScanEvent['type'][][]) {
      expect(run(...events, 'cancel')).toEqual(INITIAL_SCAN_STATE)
    }
  })

  it('error 之后的 complete 不会让它恢复', () => {
    expect(run('start', 'error', 'complete').phase).toBe('error')
  })

  it('等待播完或整理中重新 start：从第 1 轮重新开始', () => {
    expect(run('start', 'complete', 'start')).toEqual({ phase: 'scanning', round: 1, resultReady: false })
    expect(run('start', 'roundEnd', 'complete', 'start')).toEqual({ phase: 'scanning', round: 1, resultReady: false })
  })
})
