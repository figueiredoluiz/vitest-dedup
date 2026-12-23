//! Construct reports from a row's rendered body and trace.

use super::*;
use crate::corpus::records;

pub(super) fn render_case<'model>(
    reader: &Reader<'_, 'model>,
    normalizer: &mut Normalizer<'model>,
    output: Output<'_>,
    work: &mut TraceWork<'_>,
) -> TestCase {
    let traced = trace_case(reader, normalizer, &output, work);
    let names = names(reader, normalizer, &output);
    let chain = reader.chain(output.row.every);
    let (parameterization_key, views) = fingerprints(
        reader,
        normalizer,
        &output,
        ShapeUse {
            emit_views: work.diagnostics,
            trace: &traced.trace,
            chain,
        },
    );
    let mut case = row_record(reader, &output, traced, names);
    case.parameterization_key = parameterization_key;
    case.views = views;
    let keys = comparison_keys(reader, &output, chain, case.callback_form);
    case.similarity_key = keys.similarity_key;
    case.subsumption_key = keys.subsumption_key;
    case
}

fn row_record(
    reader: &Reader<'_, '_>,
    output: &Output<'_>,
    traced: Traced,
    names: Names,
) -> TestCase {
    let Traced {
        trace,
        form: callback_form,
        exclusion,
        binding_limited,
    } = traced;
    let Names {
        name,
        full_title,
        row_class,
    } = names;
    let [key, module_key, body] = output.body_keys;
    let record = reader.record;
    let row = reader
        .modifiers
        .rows
        .as_ref()
        .map(|rows| rows[output.ordinal].index);
    TestCase {
        runtime_row: record
            .runtime_row
            .and_then(|base| base.checked_add(row.unwrap_or(0))),
        row,
        row_class,
        key,
        module_key,
        body,
        trace: trace.events,
        ordinary_events: trace.ordinary_events,
        trace_complete: trace.complete,
        binding_limited,
        callback_form,
        name,
        full_title,
        may_skip: reader.may_skip,
        exclusion,
        ..record.clone()
    }
}

struct ComparisonKeys {
    similarity_key: u64,
    subsumption_key: Option<u64>,
}

fn comparison_keys(
    reader: &Reader<'_, '_>,
    output: &Output<'_>,
    chain: &str,
    callback_form: normal::CallbackForm,
) -> ComparisonKeys {
    let traced_body = reader.function.unwrap_or(reader.body);
    let modifiers = reader.modifiers;
    let form = callback_form.token();
    let unbound = &output.row.unbound;
    let case_options::Proof {
        fails,
        options,
        context,
        ..
    } = &reader.context;
    ComparisonKeys {
        similarity_key: digest(&format!(
            "{chain}{fails}\u{1}{options}\u{1}{unbound}\u{1}{context}\u{1}{form}"
        )),
        subsumption_key: (!reader.context.expects_failure
            && !(reader.dialect.placeholder)(&reader.parsed.tree, traced_body)
            && (!reader.names.table || modifiers.rows.is_some()))
        .then(|| digest(&format!("{chain}\u{1}{unbound}\u{1}{context}\u{1}{form}"))),
    }
}

struct Names {
    name: Option<Vec<String>>,
    full_title: Option<String>,
    row_class: Option<u64>,
}

fn names(reader: &Reader<'_, '_>, normalizer: &mut Normalizer<'_>, output: &Output<'_>) -> Names {
    let row = reader
        .modifiers
        .rows
        .as_ref()
        .and_then(|rows| rows.get(output.ordinal));
    let name = reader.names.comparison(row);
    let full_title = if reader.names.table {
        row.and_then(|row| reader.names.display_row(row))
    } else {
        None
    }
    .or_else(|| reader.record.full_title.clone());
    let row_class = row_class(reader, normalizer, output, name.as_deref());
    Names {
        name,
        full_title,
        row_class,
    }
}

struct ShapeUse<'a> {
    emit_views: bool,
    trace: &'a crate::behavior::Trace,
    chain: &'a str,
}

fn fingerprints<'model>(
    reader: &Reader<'_, 'model>,
    normalizer: &mut Normalizer<'model>,
    output: &Output<'_>,
    input: ShapeUse<'_>,
) -> (Option<u64>, Option<Box<records::Views>>) {
    let ShapeUse {
        emit_views,
        trace,
        chain,
    } = input;
    let [_, _, body_digest] = output.body_keys;
    let unbound = &output.row.unbound;
    let case_options::Proof {
        fails,
        options,
        context,
        ..
    } = &reader.context;
    let module_context = reader.module_context;
    let parameterization_eligible =
        trace.complete && !output.parameterization_uncertain && trace.ordinary_events != 0;
    let shape =
        (parameterization_eligible || emit_views).then(|| shape(reader, normalizer, output));
    let parameterization_key = parameterization_eligible.then(|| {
        let shape = &shape.as_ref().expect("eligible shape was rendered").0;
        digest(&format!(
            "{chain}{fails}\u{1}{options}\u{1}{unbound}\u{1}{shape}\u{1}{context}"
        ))
    });
    let views = emit_views.then(|| {
        let (shape, complete) = shape.as_ref().expect("diagnostic shape was rendered");
        Box::new(records::Views {
            body: body_digest,
            shape: complete.then(|| digest(shape)),
            trace: trace
                .complete
                .then(|| digest(&format!("{:?}", trace.events))),
            context: digest(&format!("{context}\u{1}{module_context}")),
            modifiers: digest(&format!("{chain}{fails}\u{1}{options}\u{1}{unbound}")),
        })
    });
    (parameterization_key, views)
}

fn row_class(
    reader: &Reader<'_, '_>,
    normalizer: &mut Normalizer<'_>,
    output: &Output<'_>,
    name: Option<&[String]>,
) -> Option<u64> {
    if !output.row_prefix_known {
        return None;
    }
    let row = reader.modifiers.rows.as_ref()?.get(output.ordinal)?;
    let identity = normal::row_identity::identity(normalizer, &row.value, reader.function?)?;
    let rendered = reader.names.rendered_row(row)?;
    (name?.last()? == &rendered).then(|| digest(&identity))
}

fn shape<'model>(
    reader: &Reader<'_, 'model>,
    normalizer: &mut Normalizer<'model>,
    output: &Output<'_>,
) -> (String, bool) {
    let bound = reader
        .modifiers
        .rows
        .as_ref()
        .and_then(|rows| rows.get(output.ordinal))
        .and_then(|row| normalizer.bind_row_shape(reader.parameters?, &row.value))
        .map(|(bound, _)| bound)
        .unwrap_or_default();
    normalizer.take_truncated();
    let shape = normalizer.shape(reader.body, bound, output.row.every);
    let complete = !normalizer.take_truncated();
    (shape, complete)
}

struct Traced {
    trace: crate::behavior::Trace,
    form: normal::CallbackForm,
    exclusion: Option<Exclusion>,
    binding_limited: bool,
}

fn trace_case<'model>(
    reader: &Reader<'_, 'model>,
    normalizer: &mut Normalizer<'model>,
    output: &Output<'_>,
    work: &mut TraceWork<'_>,
) -> Traced {
    let index = output.ordinal;
    let BoundRow {
        bindings: bound,
        every,
        unbound,
    } = output.row;
    let traced_body = reader.function.unwrap_or(reader.body);
    let exclusion = reader.modifiers.rows.as_ref().and_then(|rows| {
        (matches!(rows[index].value, normal::Row::Fields(_)) && !unbound.is_empty())
            .then_some(Exclusion::UnprovedTableRow)
    });
    let traced = if work.retain_tests && (exclusion.is_none() || work.diagnostics) {
        let work = if exclusion.is_none() {
            &mut *work.ordinary
        } else {
            &mut *work.diagnostic
        };
        crate::behavior::trace_within(
            normalizer,
            reader.parsed,
            traced_body,
            bound.clone(),
            *every,
            work,
        )
    } else {
        Ok((
            crate::behavior::Trace::default(),
            normalizer.callback_form(traced_body),
        ))
    };
    let binding_limited = traced.is_err() && exclusion.is_none();
    let (trace, callback_form) =
        traced.unwrap_or_else(|form| (crate::behavior::Trace::default(), form));
    Traced {
        trace,
        form: callback_form,
        exclusion,
        binding_limited,
    }
}
