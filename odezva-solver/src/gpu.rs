//! Choosing one GPU among several, so that each worker of a job service
//! can step on a GPU of its own.

/// The environment variable a solver program takes its worker's GPU from.
pub const ENV: &str = "ODEZVA_GPU";

/// Which of the GPUs `names` (in the order the solver lists them) `choice`
/// names: an index from 0, or else a part of one name, case ignored, so
/// that `3090` finds an RTX 3090 among two GPUs.
pub fn choose(names: &[String], choice: &str) -> Result<usize, String> {
    let choice = choice.trim();
    let listed = || {
        if names.is_empty() {
            return "there is none".to_owned();
        }
        let gpus: Vec<String> = names
            .iter()
            .enumerate()
            .map(|(index, name)| format!("{index}: {name}"))
            .collect();
        format!("the GPUs are {}", gpus.join(", "))
    };
    let number = choice.parse::<usize>().ok();
    if let Some(index) = number.filter(|&index| index < names.len()) {
        return Ok(index);
    }
    let wanted = choice.to_lowercase();
    let found: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| name.to_lowercase().contains(&wanted))
        .map(|(index, _)| index)
        .collect();
    match found[..] {
        [index] => Ok(index),
        [] if number.is_some() => Err(format!("there is no GPU {choice}; {}", listed())),
        [] => Err(format!("no GPU is named like '{choice}'; {}", listed())),
        _ => Err(format!(
            "several GPUs are named like '{choice}', so choose one by its index; {}",
            listed()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gpu_is_chosen_by_index_or_by_name() {
        let names = vec![
            "NVIDIA GeForce RTX 3090".to_owned(),
            "AMD Radeon(TM) Graphics".to_owned(),
            "NVIDIA GeForce RTX 3090".to_owned(),
        ];
        assert_eq!(choose(&names, "1"), Ok(1));
        assert_eq!(choose(&names, " 2 "), Ok(2));
        assert_eq!(choose(&names, "radeon"), Ok(1));
        let error = choose(&names, "7").unwrap_err();
        assert!(
            error.contains("no GPU 7") && error.contains("1: AMD"),
            "{error}"
        );
        assert!(choose(&names, "3090").unwrap_err().contains("by its index"));
        assert_eq!(choose(&names[..2], "3090"), Ok(0));
        assert!(
            choose(&names, "intel")
                .unwrap_err()
                .contains("named like 'intel'")
        );
        assert!(choose(&[], "0").unwrap_err().contains("there is none"));
    }
}
