//! 과제 지표의 계산. `flow.rs`에서 옮겼다.

use super::*;

/// 지표(설계 6.7절). `status`와 `merge`(M-13)가 잠금 밖에서 부른다. `at`은 부르는 쪽이 계산한 시각으로 채운다.
pub fn metrics(turns: &[Turn], state: &State, archive: &[ArchiveLine]) -> Metrics {
    let count = |kind: TurnKind| turns.iter().filter(|t| t.kind == kind).count() as u32;
    let humans: Vec<i64> = turns
        .iter()
        .filter(|t| t.kind == TurnKind::Human)
        .map(|t| t.at)
        .collect();
    let since = humans.iter().copied().min().unwrap_or(0);
    let archived = || {
        archive.iter().filter_map(|line| match line {
            ArchiveLine::Task(task) => Some(task),
            ArchiveLine::Decision { .. } => None,
        })
    };

    let mut done: BTreeSet<&TaskKey> = BTreeSet::new();
    done.extend(
        state
            .completions
            .iter()
            // 직접 작업 보고는 통합 확인(landed_at)을 받지 않으므로 성공한 보고 시각으로 센다
            .filter(|c| {
                c.landed_at.is_some_and(|at| at >= since)
                    || (c.direct && c.outcome == WorkOutcome::Succeeded && c.received_at >= since)
            })
            .filter_map(|c| c.key.as_ref()),
    );
    done.extend(
        archived()
            .filter(|t| t.landed_at.is_some_and(|at| at >= since))
            .map(|t| &t.key),
    );

    // 사건: 배정 시작(키, 시각, Build·Fix인가)과 완료 보고 수신. 하위 배정과 예약 기록은 사건이 아니다
    let mut starts: Vec<(i64, &TaskKey, bool)> = state
        .dispatches
        .iter()
        .filter(|d| d.counts())
        .map(|d| (d.started_at, &d.key, d.is_work()))
        .collect();
    let mut events: Vec<i64> = state.completions.iter().map(|c| c.received_at).collect();
    for task in archived() {
        events.push(task.received_at);
        for d in task.dispatches.iter().filter(|d| !d.sub) {
            let work = matches!(d.purpose, Purpose::Build | Purpose::Fix);
            starts.push((d.started_at, &task.key, work));
        }
    }
    starts.sort();
    let mut unattended: Vec<&TaskKey> = Vec::new();
    for (index, (started, key, work)) in starts.iter().enumerate() {
        let before = starts
            .get(..index)
            .unwrap_or_default()
            .iter()
            .map(|s| s.0)
            .chain(events.iter().copied().filter(|at| at <= started))
            .max();
        if let (true, Some(before)) = (*work, before)
            && !humans.iter().any(|at| (before..=*started).contains(at))
        {
            unattended.push(key);
        }
    }
    let unattended_dispatches = unattended.len() as u32;
    let unattended_tasks = unattended.into_iter().collect::<BTreeSet<_>>().len() as u32;

    let sub_dispatches = state
        .dispatches
        .iter()
        .filter(|d| d.is_sub() && !d.is_reservation())
        .count()
        + archived()
            .flat_map(|t| &t.dispatches)
            .filter(|d| d.sub)
            .count();
    let done_tasks = done.len() as u32;
    Metrics {
        at: 0,
        since,
        human_turns: humans.len() as u32,
        done_tasks,
        turns_per_task: (done_tasks > 0).then(|| humans.len() as f64 / done_tasks as f64),
        unattended_dispatches,
        unattended_tasks,
        subagent_calls: count(TurnKind::Subagent),
        workflow_runs: count(TurnKind::Workflow),
        sub_dispatches: sub_dispatches as u32,
    }
}
