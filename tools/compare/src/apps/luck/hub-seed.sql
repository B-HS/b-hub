INSERT INTO luck_episodes (id, draw_date, is_drawn) VALUES (1, '20021207', 1), (2, '20021214', 1), (3, '20021221', 0);

INSERT INTO luck_results (id, episode_id, num1, num2, num3, num4, num5, num6, bonus_num, draw_date, rank1_winners, rank1_prize, rank1_total_prize, rank2_winners, rank2_prize, rank2_total_prize, rank3_winners, rank3_prize, rank3_total_prize, rank4_winners, rank4_prize, rank4_total_prize, rank5_winners, rank5_prize, rank5_total_prize, total_sales, related_sales, win_type0, win_type1, win_type2, win_type3, total_winners, game_seq_no) VALUES
    (1, 1, 10, 23, 29, 33, 37, 40, 16, '20021207', 0, 0, 0, 1, 143934100, 143934100, 28, 5140500, 143934000, 2537, 113400, 287695800, 40155, 10000, 401550000, 3681782000, 0, NULL, NULL, NULL, NULL, NULL, NULL),
    (2, 2, 9, 13, 21, 25, 32, 42, 2, '20021214', 1, 2002006800, 2002006800, 2, 94866800, 189733600, 103, 1842000, 189726000, 3763, 100800, 379310400, 65704, 10000, 657040000, 4904274000, 0, 1, 0, 0, 0, 69573, 2);
