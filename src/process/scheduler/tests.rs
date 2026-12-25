use super::{IDLE_SLOT, Scheduler, TaskState, next_ready_slot};

#[test]
fn scheduler_visits_ready_task_before_idle_context() {
    let mut scheduler = Scheduler::new();
    scheduler.tasks[1].state = TaskState::Ready;

    assert_eq!(next_ready_slot(&scheduler, 0), 1);
    assert_eq!(next_ready_slot(&scheduler, 1), IDLE_SLOT);
}

#[test]
fn scheduler_returns_to_idle_context_before_wrapping_to_ready_task() {
    let mut scheduler = Scheduler::new();
    scheduler.tasks[0].state = TaskState::Ready;

    assert_eq!(next_ready_slot(&scheduler, IDLE_SLOT - 1), IDLE_SLOT);
}
