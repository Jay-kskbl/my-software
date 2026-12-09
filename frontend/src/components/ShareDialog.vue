<script setup lang="ts">
import { ElMessage } from 'element-plus'
import { ref, watch } from 'vue'

import { errorMessage } from '../api/client'
import { addShare, listShares, removeShare } from '../api/documents'
import type { DocumentItem, Share } from '../api/types'
import { m } from '../i18n'
import { formatTime } from '../utils/format'

const props = defineProps<{ document: DocumentItem | null }>()
const emit = defineEmits<{ close: [] }>()

const shares = ref<Share[]>([])
const loading = ref(false)
const username = ref('')
const adding = ref(false)

/** 对话框此刻显示的还是不是这个文档（等待期间可能已关闭，或换成了别的文档） */
function isCurrent(documentId: string): boolean {
  return props.document?.id === documentId
}

async function load(documentId: string) {
  // 共享或取消共享返回时对话框已关闭、或换成了别的文档：不再取这个文档的名单，
  // 也不去动加载状态（否则会让另一个文档的表格一直转圈）
  if (!isCurrent(documentId)) return
  loading.value = true
  try {
    const items = await listShares(documentId)
    // 晚到的旧名单（换了文档或已关闭）丢掉，不覆盖当前文档的名单
    if (isCurrent(documentId)) shares.value = items
  } catch (error) {
    // 已关闭或换了文档时不弹提示：那已经不是用户眼前这个文档的事
    if (isCurrent(documentId)) ElMessage.error(errorMessage(error))
  } finally {
    if (isCurrent(documentId)) loading.value = false
  }
}

// 每次换一个文档打开对话框，都重新读取它的共享名单
watch(
  () => props.document,
  (document) => {
    shares.value = []
    username.value = ''
    // 上一个文档的名单可能还没返回：由这里收起加载状态，新文档的 load 会再打开
    loading.value = false
    if (document) void load(document.id)
  },
  { immediate: true },
)

// onAdd、onRemove 开头先记下文档：等待期间对话框可能被关闭（props.document 变成 null），
// 原来之后再取 props.document.id 会抛 TypeError，在“已共享给…”之后多弹一条“发生了未预期的错误”
async function onAdd() {
  const doc = props.document
  const name = username.value.trim()
  if (!doc || !name) return
  adding.value = true
  try {
    await addShare(doc.id, name)
    // 已经换成别的文档时，不清掉用户正在那边输入的用户名
    if (isCurrent(doc.id)) username.value = ''
    ElMessage.success(m().share.added(name))
    await load(doc.id)
  } catch (error) {
    ElMessage.error(errorMessage(error))
  } finally {
    adding.value = false
  }
}

async function onRemove(share: Share) {
  const doc = props.document
  if (!doc) return
  try {
    await removeShare(doc.id, share.user.id)
    ElMessage.success(m().share.removed(share.user.username))
    await load(doc.id)
  } catch (error) {
    ElMessage.error(errorMessage(error))
  }
}
</script>

<template>
  <el-dialog
    :model-value="document !== null"
    :title="document ? m().share.title(document.filename) : ''"
    width="min(520px, 92vw)"
    @close="emit('close')"
  >
    <p class="share-hint">{{ m().share.hint }}</p>
    <el-form class="share-add" @submit.prevent="onAdd">
      <el-input v-model="username" :placeholder="m().share.placeholder" />
      <el-button type="primary" native-type="submit" :loading="adding" :disabled="!username.trim()">
        {{ m().share.submit }}
      </el-button>
    </el-form>
    <el-table v-loading="loading" :data="shares" :empty-text="m().share.empty">
      <el-table-column :label="m().share.colUser" prop="user.username" />
      <el-table-column :label="m().share.colTime">
        <template #default="{ row }: { row: Share }">{{ formatTime(row.created_at) }}</template>
      </el-table-column>
      <el-table-column :label="m().share.colActions" width="100">
        <template #default="{ row }: { row: Share }">
          <el-button link type="danger" @click="onRemove(row)">{{ m().share.remove }}</el-button>
        </template>
      </el-table-column>
    </el-table>
  </el-dialog>
</template>

<style scoped>
.share-hint {
  margin: 0 0 12px;
  color: var(--app-text-regular);
  font-size: 13px;
}

.share-add {
  display: flex;
  gap: 8px;
  margin-bottom: 12px;
}
</style>
