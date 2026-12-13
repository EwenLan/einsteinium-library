#[cfg(test)]
mod tests {
    use crate::*;

    const TRANSITIONS: &[TransitionRule] = &[TransitionRule {
        from: "queued",
        event: "start",
        to: "succeeded",
        effects: &["work"],
    }];

    fn descriptor() -> AgentDescriptor {
        AgentDescriptor {
            kind: "test",
            mode: ExecutionMode::Durable,
            class: ExecutionClass::Batch,
            priority: JobPriority::Batch,
            initial_state: "queued",
            transitions: TRANSITIONS,
            terminal_states: &["succeeded"],
            effects: &["work"],
        }
    }

    #[test]
    fn valid_table_passes() {
        assert!(validate_descriptor(&descriptor()).is_ok());
    }

    #[test]
    fn missing_effect_is_rejected() {
        let mut value = descriptor();
        value.effects = &[];
        assert_eq!(
            validate_descriptor(&value),
            Err(DescriptorError::UnknownEffect("test", "work"))
        );
    }

    #[test]
    fn missing_start_is_rejected() {
        let mut value = descriptor();
        value.transitions = &[];
        assert_eq!(
            validate_descriptor(&value),
            Err(DescriptorError::MissingStart("test"))
        );
    }

    #[test]
    fn terminal_outgoing_is_rejected() {
        const BAD: &[TransitionRule] = &[
            TransitionRule {
                from: "queued",
                event: "start",
                to: "succeeded",
                effects: &["work"],
            },
            TransitionRule {
                from: "succeeded",
                event: "again",
                to: "succeeded",
                effects: &["work"],
            },
        ];
        let mut value = descriptor();
        value.transitions = BAD;
        assert_eq!(
            validate_descriptor(&value),
            Err(DescriptorError::TerminalOutgoing("test", "succeeded"))
        );
    }
}
