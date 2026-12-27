import PhotosUI
import SwiftUI

/// New project, and the saved ones.
struct HomeView: View {
    let open: (URL) -> Void
    @State private var projects: [Project] = []
    @State private var renaming: Project?
    @State private var name = ""
    @State private var deleting: Project?
    @State private var isAbout = false
    @State private var isTaken = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack {
                    Image("Logo").resizable().frame(width: 34, height: 34).cornerRadius(8).accessibilityHidden(true)
                    Text(verbatim: "Gume").font(.title2.bold())
                    Spacer()
                    IconButton("info.circle", "About") { isAbout = true }
                }
                Button { open(Project.newFile()) } label: {
                    HStack(spacing: 14) {
                        Image(systemName: "plus").font(.title2.weight(.semibold))
                        VStack(alignment: .leading, spacing: 2) {
                            Text("New project").font(.headline)
                            Text("Cut, caption and share a video").font(.caption).opacity(0.75)
                        }
                        Spacer()
                    }
                    .padding(20)
                    .foregroundColor(Palette.onPrimary)
                    .background(Palette.primary, in: RoundedRectangle(cornerRadius: 14))
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("new-project")
                if !projects.isEmpty {
                    Text("Your projects").font(.headline)
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 150, maximum: 220), spacing: 14)], spacing: 18) {
                        ForEach(projects) { card($0) }
                    }
                }
            }
            .padding(20)
            .frame(maxWidth: 1000)
            .frame(maxWidth: .infinity)
        }
        .task {
            projects = Project.all()
            await Task.detached(priority: .utility) { Project.forgetUnused() }.value
        }
        .sheet(isPresented: $isAbout) { AboutView() }
        .alert("Rename", isPresented: isThere($renaming), presenting: renaming) { project in
            TextField("Name", text: $name)
            Button("Cancel", role: .cancel) {}
            Button("Rename") {
                isTaken = !project.rename(to: name)
                projects = Project.all()
            }
        }
        .alert("There is already a project with this name", isPresented: $isTaken) { Button("OK") {} }
        .confirmationDialog("Delete this project?", isPresented: isThere($deleting), titleVisibility: .visible, presenting: deleting) { project in
            Button("Delete", role: .destructive) {
                project.delete()
                projects = Project.all()
            }
        } message: { _ in
            Text("This can't be undone. Videos already exported stay in Photos.")
        }
    }

    private func isThere<T>(_ value: Binding<T?>) -> Binding<Bool> {
        Binding { value.wrappedValue != nil } set: { if !$0 { value.wrappedValue = nil } }
    }

    private func title(_ project: Project) -> String {
        project.name ?? project.changed.formatted(date: .abbreviated, time: .shortened)
    }

    private func card(_ project: Project) -> some View {
        Button { open(project.file) } label: { ProjectCard(project: project, title: title(project)) }
            .buttonStyle(.plain)
            .contextMenu {
                Button {
                    name = project.name ?? ""
                    renaming = project
                } label: { Label("Rename", systemImage: "pencil") }
                Button {
                    project.duplicate(as: title(project))
                    projects = Project.all()
                } label: { Label("Duplicate", systemImage: "plus.square.on.square") }
                Button(role: .destructive) { deleting = project } label: { Label("Delete", systemImage: "trash") }
            }
    }
}

private struct ProjectCard: View {
    let project: Project
    let title: String
    @State private var peek: Project.Peek?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ZStack(alignment: .bottomTrailing) {
                Palette.card
                if let picture = peek?.picture {
                    Image(decorative: picture, scale: 1).resizable().scaledToFill()
                        .frame(minWidth: 0, maxWidth: .infinity, minHeight: 0, maxHeight: .infinity)
                }
                if let peek, peek.duration > 0 {
                    Text(clockText(peek.duration)).font(.caption2.monospacedDigit()).padding(.horizontal, 6)
                        .padding(.vertical, 3).background(.black.opacity(0.6), in: Capsule()).padding(8)
                }
            }
            .aspectRatio(1.2, contentMode: .fit)
            .clipShape(RoundedRectangle(cornerRadius: 12))
            Text(title).font(.subheadline.weight(.medium)).lineLimit(1)
        }
        .task(id: project.changed) { peek = await project.peek() }
        .accessibilityElement(children: .combine)
    }
}
