use crate::{cache_manager::CacheManager, config::ProxyConfig, data::PostgreSQLDataManager};
use rocket::{Build, Config, Rocket, routes};
use std::sync::Arc;

mod admin;
mod admin_country_profiles;
mod admin_plans;
mod admin_providers;
mod admin_users;
mod analytics;
mod auth;
mod get_all_users;
mod get_user_by_username;
mod get_user_domains;
mod health;
mod metrics;
mod notifications; // User Notifications
mod reload_config;
mod stats; // Includes plans_usage_stats for hourly scraping
mod tms; // Traffic Multiplier System

pub fn rocket(
    proxy_config: Arc<ProxyConfig>,
    data_manager: Arc<PostgreSQLDataManager>,
    cache_manager: Arc<CacheManager>,
) -> Rocket<Build> {
    let config = Config {
        port: 5000,
        address: "0.0.0.0".parse().unwrap(), // Bind to all interfaces for external access
        ..Config::release_default()
    };

    rocket::build()
        .configure(config)
        .mount(
                "/",
                routes![
                    // Public endpoints
                    health::health,
                    metrics::metrics_endpoint,
                
                // Legacy user endpoints
                get_all_users::route,
                get_user_by_username::route,
                get_user_domains::route,
                
                // Admin endpoints
                reload_config::route,
                
                // Provider management
                admin_providers::list_providers,
                admin_providers::get_provider,
                admin_providers::create_provider,
                admin_providers::update_provider,
                admin_providers::delete_provider,
                admin_providers::reload_provider,
                
                // Plan management
                admin_plans::list_plans,
                admin_plans::get_plan,
                admin_plans::create_plan,
                admin_plans::update_plan,
                
                // Country profile management
                admin_country_profiles::list_country_profiles,
                admin_country_profiles::get_country_profile,
                admin_country_profiles::create_country_profile,
                admin_country_profiles::update_country_profile,
                admin_country_profiles::delete_country_profile,
                
                // Stats & Analytics
                stats::system_stats,
                stats::user_stats,
                stats::provider_stats,
                stats::plans_usage_stats,
                
                // Analytics (Daily Usage & Domain Traffic)
                analytics::get_domain_traffic,
                analytics::get_daily_usage,
                analytics::get_usage_summary,
                
                // Grafana Stats (public, no auth for easier integration)
                stats::grafana_top_domains,
                stats::grafana_users_overview,
                stats::grafana_bandwidth_timeline,
                
                // User Management
                admin_users::list_users,
                admin_users::get_all_users_with_stats,
                admin_users::get_plans_usage_summary,
                admin_users::get_user,
                admin_users::create_user,
                admin_users::add_plan_to_user,
                admin_users::delete_user,
                admin_users::update_user_limit,
                admin_users::update_user_balance,
                admin_users::update_user_password,
                admin_users::add_user_balance,
                admin_users::block_user,
                admin_users::unblock_user,
                admin_users::get_proxy_credentials,
                
                // TMS (Traffic Multiplier System)
                tms::update_traffic_multiplier,
                tms::get_traffic_multiplier,
                
                // Notifications
                notifications::get_user_notifications,
                notifications::mark_notification_read,
                notifications::dismiss_notification,
                notifications::delete_notification,
                
                // Bulk Notifications (for delivery system)
                notifications::get_pending_notifications,
                notifications::mark_notifications_delivered,
            ],
        )
        .manage(proxy_config)
        .manage(data_manager)
        .manage(cache_manager)
}
