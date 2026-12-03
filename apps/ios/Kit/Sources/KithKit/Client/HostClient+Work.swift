import Foundation

/// `workItems` params: both filters are optional and left out when nil.
struct WorkItemsParams: Encodable {
    var project: String?
    var agent: String?
}

/// What the Work screen asks of one computer (owner only). A host from before Work answers "unknown method"
/// (`isUnknownMethod`). Not in the generated contract yet: the call goes by name, the way the contract's own do.
public protocol WorkHost: Sendable {
    func workItems(project: String?, agent: String?) async throws -> WorkAnswer
    /// The owner's page of one project (`projectPage`). A host from before project pages answers "unknown method".
    func projectPage(project: String) async throws -> HostContract.ProjectPage
}

/// A host double that predates project pages answers as an older host does.
public extension WorkHost {
    func projectPage(project: String) async throws -> HostContract.ProjectPage {
        throw HostError.http(404, "unknown method")
    }
}

extension HostClient: WorkHost {
    public func workItems(project: String?, agent: String?) async throws -> WorkAnswer {
        try await call("workItems", WorkItemsParams(project: project, agent: agent))
    }

    public func projectPage(project: String) async throws -> HostContract.ProjectPage {
        try await call(.projectPage, HostContract.ProjectPageParams(project: project))
    }
}
