-- find_published
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and `content_entries`.`public_slug` = ?

-- published
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 10

-- published, further on
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 10 offset 20

-- published, in a category
select `id`, `type`, `title`, `slug`, `public_slug`, `excerpt`, `status`, `trashed_status`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `month`, `created_at`, `updated_at`, `body` from (with content_few (entry_id, term) as ((select `taggables`.`taggable_id` as `entry_id`, 0 as `term` from (select `branch`.`tag_id` from (select distinct `branch`.`tag_id` from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = ?
and top.slug = ?
and cast(tags.type as binary) = ?
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < ?
and cast(tags.type as binary) = ?) select tag_id from branch) branch) as `branch`) terms straight_join `taggables` where `taggables`.`tag_id` = `terms`.`tag_id`
and `taggables`.`taggable_type` = ? limit 101)) ((select `content_entries`.`id` as `entry_id` from (select distinct `entry_id` from `content_few` where term = 0) few straight_join content_entries where `content_entries`.`id` = `few`.`entry_id`
and `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and ((select count(*) from content_few where term = 0) <= 100) order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 10)
union all
(select `content_entries`.`id` as `entry_id` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and `content_entries`.`id` in (select `taggables`.`taggable_id` from `taggables` where `taggables`.`taggable_type` = ?
and `taggables`.`tag_id` in (select `branch`.`tag_id` from (select distinct `branch`.`tag_id` from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = ?
and top.slug = ?
and cast(tags.type as binary) = ?
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < ?
and cast(tags.type as binary) = ?) select tag_id from branch) branch) as `branch`))
and not ((select count(*) from content_few where term = 0) <= 100) order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 10))) few straight_join content_entries where `content_entries`.`id` = `few`.`entry_id`

-- published, all of a category
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and `content_entries`.`id` in (select `taggables`.`taggable_id` from `taggables` where `taggables`.`taggable_type` = ?
and `taggables`.`tag_id` in (select `branch`.`tag_id` from (select distinct `branch`.`tag_id` from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = ?
and top.slug = ?
and cast(tags.type as binary) = ?
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < ?
and cast(tags.type as binary) = ?) select tag_id from branch) branch) as `branch`)) order by `content_entries`.`published_at` desc, `content_entries`.`id` desc

-- published, all of a category with few
select `id`, `type`, `title`, `slug`, `public_slug`, `excerpt`, `status`, `trashed_status`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `month`, `created_at`, `updated_at`, `body` from (select `content_entries`.`id` as `entry_id` from (select distinct `taggables`.`taggable_id` as `entry_id` from (select `branch`.`tag_id` from (select distinct `branch`.`tag_id` from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = ?
and top.slug = ?
and cast(tags.type as binary) = ?
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < ?
and cast(tags.type as binary) = ?) select tag_id from branch) branch) as `branch`) terms straight_join `taggables` where `taggables`.`tag_id` = `terms`.`tag_id`
and `taggables`.`taggable_type` = ?) few straight_join content_entries where `content_entries`.`id` = `few`.`entry_id`
and `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc) few straight_join content_entries where `content_entries`.`id` = `few`.`entry_id`

-- published, counted in a category
select count(*) as `aggregate` from (with content_few (entry_id, term) as ((select `taggables`.`taggable_id` as `entry_id`, 0 as `term` from (select `branch`.`tag_id` from (select distinct `branch`.`tag_id` from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = ?
and top.slug = ?
and cast(tags.type as binary) = ?
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < ?
and cast(tags.type as binary) = ?) select tag_id from branch) branch) as `branch`) terms straight_join `taggables` where `taggables`.`tag_id` = `terms`.`tag_id`
and `taggables`.`taggable_type` = ? limit 101)) ((select `content_entries`.`id` as `entry_id` from (select distinct `entry_id` from `content_few` where term = 0) few straight_join content_entries where `content_entries`.`id` = `few`.`entry_id`
and `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and ((select count(*) from content_few where term = 0) <= 100))
union all
(select `content_entries`.`id` as `entry_id` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and `content_entries`.`id` in (select `taggables`.`taggable_id` from `taggables` where `taggables`.`taggable_type` = ?
and `taggables`.`tag_id` in (select `branch`.`tag_id` from (select distinct `branch`.`tag_id` from (with recursive branch (tag_id, step) as (select top.tag_id, 1 from content_terms top join tags on tags.id = top.tag_id where top.kind = ?
and top.slug = ?
and cast(tags.type as binary) = ?
union all
select below.tag_id, branch.step + 1 from content_terms below join branch on below.parent_id = branch.tag_id join tags on tags.id = below.tag_id where branch.step < ?
and cast(tags.type as binary) = ?) select tag_id from branch) branch) as `branch`))
and not ((select count(*) from content_few where term = 0) <= 100)))) few

-- published, narrowed by the site
select `content_entries`.`id`, `content_entries`.`type`, `content_entries`.`title`, `content_entries`.`slug`, `content_entries`.`public_slug`, `content_entries`.`body`, `content_entries`.`excerpt`, `content_entries`.`status`, `content_entries`.`trashed_status`, `content_entries`.`author_id`, `content_entries`.`parent_id`, `content_entries`.`menu_order`, `content_entries`.`featured_media`, `content_entries`.`published_at`, `content_entries`.`month`, `content_entries`.`created_at`, `content_entries`.`updated_at` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?
and `content_entries`.`author_id` = ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 10

-- published, counted
select count(*) as `aggregate` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ?

-- the tags most posts have
select `tags`.`id`, `tags`.`name`, `content_terms`.`slug`, `content_terms`.`description`, `content_terms`.`parent_id` from `content_terms` inner join `tags` on `tags`.`id` = `content_terms`.`tag_id` inner join (select `counted`.`tag_id`, `counted`.`posts` from (select `taggables`.`tag_id` as `tag_id`, count(*) as `posts` from `taggables` inner join `content_entries` on `content_entries`.`id` = `taggables`.`taggable_id` where `taggables`.`taggable_type` = ?
and `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`published_at` <= ? group by `taggables`.`tag_id`) as `counted` inner join `tags` on `tags`.`id` = `counted`.`tag_id` where `tags`.`type` = ?
and cast(tags.type as binary) = ? order by `counted`.`posts` desc, `counted`.`tag_id` asc limit 45) as `used` on `used`.`tag_id` = `content_terms`.`tag_id` where `content_terms`.`kind` = ?
and `tags`.`type` = ?
and cast(tags.type as binary) = ?

-- next_to
(select `id`, `title`, `public_slug`, `excerpt`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `updated_at`, `type` as `kind`, ? as `side` from content_entries force index (content_entries_type_status_published_at_index) where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` = ?
and `content_entries`.`published_at` <= ?
and `content_entries`.`id` < ? order by `content_entries`.`id` desc limit 1)
union all
(select `id`, `title`, `public_slug`, `excerpt`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `updated_at`, `type` as `kind`, ? as `side` from content_entries force index (content_entries_type_status_published_at_index) where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` = (select `content_entries`.`published_at` from content_entries force index (content_entries_type_status_published_at_index) where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` < ? order by `content_entries`.`published_at` desc limit 1) order by `content_entries`.`id` desc limit 1)
union all
(select `id`, `title`, `public_slug`, `excerpt`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `updated_at`, `type` as `kind`, ? as `side` from content_entries force index (content_entries_type_status_published_at_index) where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` = ?
and `content_entries`.`published_at` <= ?
and `content_entries`.`id` > ? order by `content_entries`.`id` asc limit 1)
union all
(select `id`, `title`, `public_slug`, `excerpt`, `author_id`, `parent_id`, `menu_order`, `featured_media`, `published_at`, `updated_at`, `type` as `kind`, ? as `side` from content_entries force index (content_entries_type_status_published_at_index) where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` = (select `content_entries`.`published_at` from content_entries force index (content_entries_type_status_published_at_index) where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and `content_entries`.`id` <> ?
and `content_entries`.`published_at` > ?
and `content_entries`.`published_at` <= ? order by `content_entries`.`published_at` asc limit 1) order by `content_entries`.`id` asc limit 1)

-- the list of posts, for an administrator
select `id`, `title`, `status`, `trashed_status`, `author_id`, `published_at`, `updated_at`, `public_slug`, `parent_id`, `menu_order`, (((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?) as `known` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and not (`status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?) order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 20 offset 0

-- the drafts, for an administrator
select `id`, `title`, `status`, `trashed_status`, `author_id`, `published_at`, `updated_at`, `public_slug`, `parent_id`, `menu_order`, (((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?) as `known` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?)
or not (((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?)) order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 20 offset 0

-- the list of posts, for a contributor
select `id`, `title`, `status`, `trashed_status`, `author_id`, `published_at`, `updated_at`, `public_slug`, `parent_id`, `menu_order`, (((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?) as `known` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and not (`status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?)
and (`content_entries`.`author_id` = ?
or (`status` = ?
and cast(status as binary) = ?
and `content_entries`.`published_at` <= ?))
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 20 offset 0

-- the Trash, for a contributor
select `id`, `title`, `status`, `trashed_status`, `author_id`, `published_at`, `updated_at`, `public_slug`, `parent_id`, `menu_order`, (((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?) as `known` from `content_entries` where `content_entries`.`type` = ?
and cast(type as binary) = ?
and `status` = ?
and cast(status as binary) = ?
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ?
and (`content_entries`.`author_id` = ?
or (`status` = ?
and cast(status as binary) = ?
and `content_entries`.`published_at` <= ?))
and ((`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?)
or (`status` = ?
and cast(status as binary) = ?))
and (`content_entries`.`trashed_status` is null
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?)
or (`trashed_status` = ?
and cast(trashed_status as binary) = ?))
and (not (`status` = ?
and cast(status as binary) = ?)
or `content_entries`.`public_slug` is not null)
and ((coalesce(dayofmonth(published_at) between 1
and dayofmonth(last_day(published_at)), 0) = 1))
and `published_at` is not null
and `published_at` >= ?
and `published_at` <= ?
and ((coalesce(dayofmonth(created_at) between 1
and dayofmonth(last_day(created_at)), 0) = 1))
and `created_at` is not null
and `created_at` >= ?
and `created_at` <= ?
and ((coalesce(dayofmonth(updated_at) between 1
and dayofmonth(last_day(updated_at)), 0) = 1))
and `updated_at` is not null
and `updated_at` >= ?
and `updated_at` <= ? order by `content_entries`.`published_at` desc, `content_entries`.`id` desc limit 20 offset 0
