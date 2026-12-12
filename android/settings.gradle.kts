pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "CapRust"
// Two apps, one shared module:
// - :app is the editor ("CapRust" icon); it carries the engine .so.
// - :remote is the companion ("CapRust Remote" icon); it drives a
//   desktop over MCP and needs no engine.
// - :common holds what both use: the JSON-RPC Client and TimelineView.
include(":app", ":remote", ":common")
