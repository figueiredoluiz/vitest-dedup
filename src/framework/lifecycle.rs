//! Framework-owned meanings of intrinsic mock-state operations.

/// History, implementation and original descriptors are distinct reset dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MockReset {
    /// Clear recorded calls.
    Clear,
    /// Reset the implementation and recorded calls.
    Reset,
    /// Restore original properties or the original mock implementation.
    Restore,
}

/// Operand and receiver proofs are required before an intrinsic operation is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MockOperation {
    /// Allocate one fresh mock function.
    Factory,
    /// Apply a reset to the framework's mock registry.
    GlobalReset(MockReset),
    /// Apply a reset to one proved mock instance.
    InstanceReset(MockReset),
}

impl super::Dialect {
    /// Read an operation's framework meaning without granting authority to its spelling.
    pub(crate) fn mock_operation(&self, name: Option<&str>) -> Option<MockOperation> {
        self.mock_lifecycle
            .iter()
            .find(|(entry, _)| Some(*entry) == name)
            .map(|(_, operation)| *operation)
    }
}
