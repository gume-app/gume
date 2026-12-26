import SwiftUI

/// The frame of every panel, and which one is in it.
struct PanelView: View {
    @Binding var panel: Panel?
    let shown: Panel
    @ObservedObject var editor: Editor
    let pick: (Target) -> Void

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(title).font(.headline)
                Spacer()
                IconButton("checkmark", "Done") {
                    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
                    panel = nil
                }
                .accessibilityIdentifier("panel-done")
            }
            .padding(.leading, 16).padding(.trailing, 6).frame(height: 48)
            Divider().overlay(Palette.secondary)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) { content }
                    .padding(16)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .background(Palette.card.ignoresSafeArea(edges: .bottom))
    }

    private var title: LocalizedStringKey {
        switch shown {
        case .format: return "Format"
        case .export: return "Export"
        case .words: return "Text"
        case .textStyle: return "Style"
        case .templates: return "Templates"
        case .shapes: return "Shapes"
        case .textMotion, .animations: return "Animations"
        case .captions: return "Captions"
        case .autoCaptions: return "Automatic captions"
        case .voice: return "Voice-over"
        case .library: return "Media"
        case .speed: return "Speed"
        case .volume: return "Volume"
        case .sound: return "Sound"
        case .adjust: return "Adjust"
        case .filters: return "Filters"
        case .effects: return "Effects"
        case .transition: return "Transition"
        case .transform: return "Transform"
        case .background: return "Background"
        case .blend: return "Blend"
        case .mask: return "Mask"
        case .chroma: return "Green screen"
        case .cutout: return "Remove background"
        case .keyframes: return "Keyframes"
        }
    }

    @ViewBuilder private var content: some View {
        switch shown {
        case .format: FormatPanel(editor: editor)
        case .export: ExportPanel(editor: editor)
        case .library: LibraryPanel(editor: editor, pick: pick)
        case .voice: VoicePanel(editor: editor)
        case .autoCaptions: AutoCaptionsPanel(editor: editor) { panel = .captions }
        case .captions: CaptionsPanel(editor: editor)
        case .words: WordsPanel(editor: editor)
        case .textStyle: TextStylePanel(editor: editor)
        case .templates: TemplatesPanel(editor: editor)
        case .shapes: ShapesPanel(editor: editor)
        case .textMotion: TextMotionPanel(editor: editor)
        default:
            if let clip = editor.timeline.selectedClip { clipPanel(clip) } else { Hint("Select a clip first") }
        }
    }

    @ViewBuilder private func clipPanel(_ clip: Clip) -> some View {
        switch shown {
        case .speed: SpeedPanel(editor: editor, clip: clip)
        case .volume: VolumePanel(editor: editor, clip: clip)
        case .sound: SoundPanel(editor: editor, clip: clip)
        case .adjust: AdjustPanel(editor: editor, clip: clip)
        case .filters: FiltersPanel(editor: editor, pictures: editor.pictures, clip: clip)
        case .effects: EffectsPanel(editor: editor, pictures: editor.pictures, clip: clip)
        case .animations: AnimationsPanel(editor: editor, clip: clip)
        case .transition: TransitionPanel(editor: editor, pictures: editor.pictures, clip: clip)
        case .transform: TransformPanel(editor: editor, clip: clip)
        case .background: BackgroundPanel(editor: editor, clip: clip)
        case .blend: BlendPanel(editor: editor, clip: clip)
        case .mask: MaskPanel(editor: editor, clip: clip)
        case .chroma: ChromaPanel(editor: editor, clip: clip)
        case .cutout: CutoutPanel(editor: editor, clip: clip)
        case .keyframes: KeyframesPanel(editor: editor, clip: clip)
        default: EmptyView()
        }
    }
}
