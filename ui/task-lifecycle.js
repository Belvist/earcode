// Project only what the engine reported, plus the explicit state of this view.
// A read-only watch never submits work, and a lost watch does not end a task.
const outcomes = {
  completed: ['completed', 'Задача завершена'],
  failed: ['failed', 'Задача завершилась с ошибкой'],
  incomplete: ['incomplete', 'Задача не завершена'],
  declined: ['declined', 'Действие отклонено'],
  rolled_back: ['interrupted', 'Изменения отменены'],
  verification_rejected: ['incomplete', 'Проверка отклонила результат'],
  verification_unavailable: ['incomplete', 'Результат не проверен'],
  verification_incomplete: ['incomplete', 'Проверка не завершена'],
  partial: ['failed', 'Задача завершилась частично'],
  conflict: ['failed', 'Конфликт изменений'],
  recovery_required: ['failed', 'Требуется восстановление'],
}

export function taskLifecycle(turn, view, reviewPending) {
  if (turn?.mode !== 'agent') return null
  if (view) {
    if (reviewPending) return { phase: 'review' } // Existing actionable approval notice.
    if (view.watchPending) return { phase: 'reconnecting', label: 'Подключаюсь к той же задаче' }
    if (!view.turn) return { phase: 'submitting', label: 'Отправляю задачу' }
    if (view.queued) return { phase: 'queued', label: 'В очереди после другой задачи' }
    return { phase: 'running', label: 'Задача выполняется' }
  }
  // Compare the server's canonical Stop reason, not its translated display text.
  if (turn.outcome === 'failed' && turn.error === '\u041e\u0441\u0442\u0430\u043d\u043e\u0432\u043b\u0435\u043d\u043e') {
    return { phase: 'stopped', label: 'Задача остановлена', details: true }
  }
  if (Object.hasOwn(outcomes, turn.outcome)) {
    const [phase, label] = turn.outcome === 'completed' && turn.error ? outcomes.failed : outcomes[turn.outcome]
    return { phase, label, details: !!turn.error }
  }
  if (turn.disconnected) {
    return { phase: 'disconnected', label: 'Связь с задачей потеряна', details: true }
  }
  if (turn.error) return { phase: 'failed', label: outcomes.failed[1], details: true }
  if (!turn.outcome && turn.turn_id) return { phase: 'interrupted', label: 'Задача была прервана', details: true }
  return null
}
