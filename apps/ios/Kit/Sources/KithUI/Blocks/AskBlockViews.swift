import KithKit
import SwiftUI

/// The tinted decision surface a choice and a form sit on: the author agent's colour pair at low strength, the same
/// recipe as `DecisionCard`, so an ask is one colour with the agent's face.
private struct AskSurface<Content: View>: View {
    let agent: String?
    let heading: String?
    /// The agent's stored colour for the tint: the screen resolves it from the agent (`BlockContext.agentColor`).
    let color: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: BlockMetrics.blockSpacing) {
            if (agent?.isEmpty == false) || heading != nil {
                HStack(alignment: .top, spacing: 8) {
                    AgentFace(agent: agent, size: BlockMetrics.surfaceFace, color: color ?? "")
                    if let heading { Text(heading).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink) }
                }
            }
            content
        }
        .padding(BlockMetrics.surfacePadding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(AgentTint.resolve(color).b.opacity(BlockMetrics.tintStrength),
                    in: RoundedRectangle(cornerRadius: KithRadius.card, style: .continuous))
        .accessibilityElement(children: .contain)
    }
}

/// A question only the person can answer. All options look the same: none is primary, ink or tinted, so an agent can't
/// steer the answer by emphasis. Answered or lapsed, it folds to a pill.
struct ChoiceBlockView: View {
    let block: Blocks.Block
    let choice: Blocks.ChoiceBlock
    let context: BlockContext
    @State private var picked: [String] = []
    @State private var sent = false

    private var multi: Bool { choice.multi == true }

    var body: some View {
        if let answered = block.answered {
            let ids = answered.picked ?? []
            let names = ids.map { id in choice.options.first { $0.id == id }?.label ?? id }
            BlockPill(check: true, lead: "You picked", bold: names.isEmpty ? nil : names.joined(separator: ", "),
                      time: BlockFormat.clock(ms: answered.at))
        } else if BlockFormat.lapsed(until: choice.until, now: context.now), let until = choice.until {
            BlockPill(check: false, lead: "No longer needed", bold: nil, time: BlockFormat.clock(ms: until))
        } else {
            AskSurface(agent: block.agent, heading: choice.ask, color: context.agentColor(block.agent)) {
                VStack(spacing: BlockMetrics.optionGap) {
                    ForEach(choice.options, id: \.id) { option in optionButton(option) }
                }
                if multi {
                    Button {
                        sent = true
                        context.onPick(picked)
                    } label: {
                        Text("Done").font(.subheadline.weight(.semibold)).foregroundStyle(Palette.background)
                            .frame(maxWidth: .infinity, minHeight: BlockMetrics.buttonHeight)
                            .background(Palette.ink, in: RoundedRectangle(cornerRadius: BlockMetrics.optionRadius, style: .continuous))
                    }
                    .buttonStyle(PressScale())
                    .disabled(picked.isEmpty || sent)
                    .opacity(picked.isEmpty || sent ? 0.4 : 1)
                }
            }
        }
    }

    private func optionButton(_ option: Blocks.ChoiceOption) -> some View {
        let chosen = picked.contains(option.id)
        return Button {
            if multi {
                if let i = picked.firstIndex(of: option.id) { picked.remove(at: i) } else { picked.append(option.id) }
            } else {
                picked = [option.id]
                sent = true
                context.onPick([option.id])
            }
        } label: {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(option.label).font(.subheadline.weight(chosen ? .semibold : .medium)).foregroundStyle(Palette.ink)
                        .multilineTextAlignment(.leading)
                    if let line = option.line, !line.isEmpty {
                        Text(line).font(.caption).foregroundStyle(Palette.muted).multilineTextAlignment(.leading)
                    }
                }
                Spacer(minLength: 4)
                if multi {
                    Image(systemName: chosen ? "checkmark.circle.fill" : "circle").foregroundStyle(chosen ? Palette.ink : Palette.faint)
                        .accessibilityHidden(true)
                }
            }
            .padding(.vertical, 8).padding(.horizontal, BlockMetrics.optionPaddingH)
            .frame(maxWidth: .infinity, minHeight: BlockMetrics.optionMin, alignment: .leading)
            .background(Palette.background, in: RoundedRectangle(cornerRadius: BlockMetrics.optionRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: BlockMetrics.optionRadius, style: .continuous)
                .strokeBorder(chosen ? Palette.ink : Palette.border, lineWidth: chosen ? BlockMetrics.pickedBorder : BlockMetrics.ringWidth))
            .contentShape(RoundedRectangle(cornerRadius: BlockMetrics.optionRadius, style: .continuous))
        }
        .buttonStyle(PressScale())
        .disabled(sent && !multi)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}

/// A few things at once. Value formats follow the contract's Field doc; never a secure field.
struct FormBlockView: View {
    let block: Blocks.Block
    let form: Blocks.FormBlock
    let context: BlockContext
    @State private var values: [String: String]
    @State private var sent = false
    @Environment(\.dynamicTypeSize) private var typeSize

    init(block: Blocks.Block, form: Blocks.FormBlock, context: BlockContext) {
        self.block = block
        self.form = form
        self.context = context
        // A date or time with no value starts on `now`, so what the picker shows is what is sent.
        var start: [String: String] = [:]
        for field in form.fields {
            switch field.kind {
            case .date: start[field.id] = field.value ?? FormValue.text(date: context.now)
            case .time: start[field.id] = field.value ?? FormValue.text(time: context.now)
            case .toggle: start[field.id] = FormValue.text(toggle: FormValue.toggle(field.value))
            default: start[field.id] = field.value ?? ""
            }
        }
        _values = State(initialValue: start)
    }

    private var ready: Bool {
        !sent && form.fields.allSatisfy { $0.required != true || !(values[$0.id] ?? "").isEmpty }
    }

    var body: some View {
        if let answered = block.answered {
            BlockPill(check: true, lead: "You sent", bold: form.title ?? form.submit, time: BlockFormat.clock(ms: answered.at))
        } else {
            AskSurface(agent: block.agent, heading: form.title, color: context.agentColor(block.agent)) {
                VStack(spacing: 0) {
                    ForEach(Array(form.fields.enumerated()), id: \.element.id) { index, field in
                        if index > 0 { Rectangle().fill(Palette.line).frame(height: 1) }
                        row(field)
                    }
                }
                .padding(.horizontal, BlockMetrics.factsPadding)
                .background(Palette.background, in: RoundedRectangle(cornerRadius: BlockMetrics.factsRadius, style: .continuous))
                buttons
            }
        }
    }

    private var buttons: some View {
        HStack(spacing: BlockMetrics.buttonGap) {
            Button {
                sent = true
                context.onSubmit(values)
            } label: {
                Text(form.submit).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.background)
                    .frame(maxWidth: .infinity, minHeight: BlockMetrics.buttonHeight)
                    .background(Palette.ink, in: RoundedRectangle(cornerRadius: BlockMetrics.optionRadius, style: .continuous))
            }
            .disabled(!ready).opacity(ready ? 1 : 0.4)
            Button { context.onDismiss() } label: {
                Text("Not now").font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink)
                    .frame(maxWidth: .infinity, minHeight: BlockMetrics.buttonHeight)
                    .background(Palette.background, in: RoundedRectangle(cornerRadius: BlockMetrics.optionRadius, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: BlockMetrics.optionRadius, style: .continuous).strokeBorder(Palette.border, lineWidth: BlockMetrics.ringWidth))
            }
            .disabled(sent)
        }
        .buttonStyle(PressScale())
        .padding(.top, BlockMetrics.buttonsAbove - BlockMetrics.blockSpacing)
    }

    private func row(_ field: Blocks.Field) -> some View {
        let label = Text(field.label).font(.footnote).foregroundStyle(Palette.muted)
        return Group {
            if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 4) { label; control(field) }
            } else {
                HStack(spacing: BlockMetrics.factsGap) {
                    label.frame(width: BlockMetrics.formLabelColumn, alignment: .leading)
                    control(field).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
        .padding(.vertical, BlockMetrics.factsPadding)
        .frame(maxWidth: .infinity, minHeight: BlockMetrics.formRowMin, alignment: .leading)
        .disabled(sent)
    }

    @ViewBuilder private func control(_ field: Blocks.Field) -> some View {
        let text = Binding(get: { values[field.id] ?? "" }, set: { values[field.id] = $0 })
        switch field.kind {
        case .text:
            TextField(field.label, text: text).font(.subheadline.weight(.medium))
        case .number:
            TextField(field.label, text: Binding(get: { text.wrappedValue }, set: { text.wrappedValue = FormValue.number($0) }))
                .font(.subheadline.weight(.medium)).keyboardType(.decimalPad)
        case .date:
            DatePicker(field.label, selection: Binding(get: { FormValue.date(values[field.id]) ?? context.now },
                                                       set: { values[field.id] = FormValue.text(date: $0) }),
                       displayedComponents: .date)
                .labelsHidden().environment(\.timeZone, TimeZone.current)
        case .time:
            DatePicker(field.label, selection: Binding(get: { FormValue.time(values[field.id]) ?? context.now },
                                                       set: { values[field.id] = FormValue.text(time: $0) }),
                       displayedComponents: .hourAndMinute)
                .labelsHidden()
        case .toggle:
            Toggle(field.label, isOn: Binding(get: { FormValue.toggle(values[field.id]) },
                                              set: { values[field.id] = FormValue.text(toggle: $0) }))
                .labelsHidden()
        case .pickOne:
            let options = field.options ?? []
            Menu {
                ForEach(options, id: \.id) { option in
                    Button(option.label) { values[field.id] = option.id }
                }
            } label: {
                HStack(spacing: 6) {
                    Text(options.first { $0.id == values[field.id] }?.label ?? "Choose")
                        .font(.subheadline.weight(.medium)).foregroundStyle(Palette.ink)
                    Spacer(minLength: 4)
                    Image(systemName: "chevron.up.chevron.down").font(.caption2).foregroundStyle(Palette.faint)
                }
                .frame(minHeight: BlockMetrics.tapTarget - 2 * BlockMetrics.factsPadding)
            }
        case .unknown:
            EmptyView()
        }
    }
}
