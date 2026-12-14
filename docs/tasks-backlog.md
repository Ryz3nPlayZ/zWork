# Tasks — backlog

Status: **deferred for reimplementation.**

The Tasks surface (kanban board, list view, calendar) is not in the app. The
old page was removed; the data model and the calendar component remain.

## What exists today

The Tasks page itself (board, list, `NewTaskModal`) was deleted as dead code:
nothing set `view === "tasks"` any more. What is left:

- **Frontend** — `app/src/components/scheduled/CalendarView.tsx`: month/week/day
  with task pills and events. Not imported anywhere yet; kept on purpose for a
  later calendar feature.
- **Store** — `app/src/lib/store.ts`: `fetchTasks`, `addTask`, `updateTask`,
  `updateTaskColumn`, `deleteTask`, `fetchEvents`.
- **Backend** — `sidecar-rust/src/taskstore.rs` (file-backed JSON CRUD) +
  routes at `sidecar-rust/src/server.rs` (`/api/tasks`, `/api/tasks/:id`,
  `/api/tasks/:id/column`).

## Why it's backlog

The UX is being redesigned. Rather than ship the current kanban-first layout
and then churn it, the nav entry stays hidden until the redesign lands.

## Plan

Reimplement against the new UX (TBD). The store actions and backend are
likely to be reused as-is; the frontend components are the likely rewrite
surface. When the redesign is ready:

1. Build the new page (reuse `components/scheduled/CalendarView.tsx` if it fits).
2. Add a sidebar entry and a `View` value for it.
3. If the data model changes, migrate `taskstore.rs` and the store actions
   together.
