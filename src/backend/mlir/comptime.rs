use super::*;

impl<'p> Function<'_, 'p> {
    pub(super) fn expanded_iteration(
        &mut self,
        id: LoopId,
        iterations: &'p [CheckedBlock],
        cleanup: &[CleanupStep],
    ) -> Option<Value> {
        let end = self.label();
        let mut next = end;
        if !iterations.is_empty() {
            next = self.label();
        }
        self.jump(next);
        for (index, body) in iterations.iter().enumerate() {
            if !self.begin(next) {
                break;
            }
            next = if index + 1 == iterations.len() {
                end
            } else {
                self.label()
            };
            self.frame.loops.insert(
                id,
                LoopTarget {
                    next,
                    end,
                    result: None,
                    temporary_depth: self.frame.temporaries.len(),
                },
            );
            if self.block(body).is_some() && self.cleanup(cleanup).is_some() {
                self.jump(next);
            }
        }
        self.frame.loops.remove(&id);
        self.begin(end).then(|| self.unit())
    }
}
