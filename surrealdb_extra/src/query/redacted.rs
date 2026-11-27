use std::fmt;

/// Debug-prints as `<redacted>`, in place of a bound value.
pub(crate) struct Redacted;

impl fmt::Debug for Redacted {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("<redacted>")
    }
}

/// Debug-prints a map of names, with every value as `<redacted>`.
pub(crate) struct RedactedMap<I>(pub(crate) I);

impl<I> fmt::Debug for RedactedMap<I>
where
    I: Iterator + Clone,
    I::Item: fmt::Debug,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_map()
            .entries(self.0.clone().map(|name| (name, Redacted)))
            .finish()
    }
}
