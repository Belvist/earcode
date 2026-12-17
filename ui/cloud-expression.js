// An expression tracks a typed engine event in the *current* live turn.
// Ordinary replies/commands and a disconnected watch do not prove a check.
export function cloudExpression(phase, activity, view, turn) {
  const active = phase === 'work' && !!view?.turn && !view.watchPending &&
    !view.queued && !view.stopRequested && !view.avatarPausing
  if (active && activity === 'model') return 'thinking'
  if (active && activity === 'checking') return 'checking'
  if (!view && phase === 'done' && turn?.outcome === 'completed' && !turn.error && !turn.disconnected &&
      !turn.steps?.some(step => step.blocked || ['error', 'declined'].includes(step.state)))
    return 'relief'
  return 'idle'
}
