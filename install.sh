#!/bin/bash - 
#===============================================================================
#
#          FILE: install.sh
# 
#         USAGE: curl -fsSL https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash
#                 OR
#                wget -qO- https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash
# 
#   DESCRIPTION: Lanista Installer Script.
#
#                This script installs the Lanista client into /usr/local/bin.
#                This script optionally installs the Lanista server on amd64 Linux hosts.
#
#   ENVIRONMENT: LANISTA_REPO     GitHub owner/repo to install from (default haha150/lanista)
#                LANISTA_VERSION  Release tag to install (default: latest release that is not a -beta or -rc)
#                LANISTA_NONINTERACTIVE=1  Never prompt (skip completions and server install)
#
#       OPTIONS: -p, --prefix "${INSTALL_PREFIX}"
#                      Prefix to install the Lanista client into.  Defaults to /usr/local/bin
#                      Usage: curl -fsSL https://raw.githubusercontent.com/haha150/lanista/main/install.sh | bash -s -- -p ~/.local/bin
#  REQUIREMENTS: bash, uname, tar/unzip, curl/wget, grep, awk, sudo (if not run
#                as root), install, mktemp, sha256sum/shasum/sha256
#
#          BUGS: Please report.
#
#         NOTES: Homepage: https://github.com/haha150/lanista
#                  Issues: https://github.com/haha150/lanista/issues
#
#===============================================================================
set -o nounset                              # Treat unset variables as an error

#-------------------------------------------------------------------------------
# DEFAULTS
#-------------------------------------------------------------------------------
LANISTA_REPO="${LANISTA_REPO:-haha150/lanista}"
LANISTA_VERSION="${LANISTA_VERSION:-}"
# Overridable for testing (e.g. a local HTTP server serving fake releases)
LANISTA_API_BASE="${LANISTA_API_BASE:-https://api.github.com}"
LANISTA_DOWNLOAD_BASE="${LANISTA_DOWNLOAD_BASE:-https://github.com}"
LANISTA_SERVER_ROOT="${LANISTA_SERVER_ROOT:-}"  # put before /opt and /etc when looking for a server
PREFIX="${PREFIX:-}"

if [[ -z "${PREFIX}" ]]; then
  INSTALL_PREFIX="/usr/local/bin"
fi

#-------------------------------------------------------------------------------
# FUNCTIONS
#-------------------------------------------------------------------------------
#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  print_banner
#   DESCRIPTION:  Prints a banner
#    PARAMETERS:  none
#       RETURNS:  0
#-------------------------------------------------------------------------------
print_banner() {
  cat <<-'EOF'
=========================================
 _       _    _   _  ___  ____  _____  _
| |     / \  | \ | ||_ _|/ ___||_   _|/ \
| |    / _ \ |  \| | | | \___ \  | | / _ \
| |__ / ___ \| |\  | | |  ___) | | |/ ___ \
|____/_/   \_\_| \_||___||____/  |_/_/   \_\

        open-source cyber ranges
=========================================
EOF
}


#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  command_exists
#   DESCRIPTION:  Checks if a command is available
#    PARAMETERS:  $1 = Command to check
#       RETURNS:  0 = command is available
#                 1 = command is not available
#-------------------------------------------------------------------------------
command_exists() {
    command -v "$1" >/dev/null 2>&1
}


#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  print_help
#   DESCRIPTION:  Prints out a help message
#    PARAMETERS:  none
#       RETURNS:  0
#-------------------------------------------------------------------------------
print_help() {
  local help_header
  local help_message

  help_header="Lanista Installer Script"
  help_message="Usage:
  -p INSTALL_PREFIX
      Prefix to install the Lanista client into.  Directory must already exist.
      Default = /usr/local/bin
  
  -h
      Prints this helpful message and exit."

  echo "${help_header}"
  echo ""
  echo "${help_message}"
}

#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  print_message
#   DESCRIPTION:  Prints a message all fancy like
#    PARAMETERS:  $1 = Message to print
#                 $2 = Severity. info, ok, error, warn
#       RETURNS:  Formatted Message to stdout
#-------------------------------------------------------------------------------
print_message() {
  local message
  local severity
  local red
  local green
  local yellow
  local nc

  message="${1}"
  severity="${2}"
  red='\e[0;31m'
  green='\e[0;32m'
  yellow='\e[1;33m'
  nc='\e[0m'

  case "${severity}" in
    "info" ) printf "${nc}${message}${nc}\n";;
      "ok" ) printf "${green}${message}${nc}\n";;
   "error" ) printf "${red}${message}${nc}\n";;
    "warn" ) printf "${yellow}${message}${nc}\n";;
  esac


}

#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  make_tempdir
#   DESCRIPTION:  Makes a temp dir using mktemp if available
#    PARAMETERS:  $1 = Directory template
#       RETURNS:  0 = Created temp dir. Also prints temp file path to stdout
#                 1 = Failed to create temp dir
#                 20 = Failed to find mktemp
#-------------------------------------------------------------------------------
make_tempdir() {
  local template
  local tempdir
  local tempdir_rcode

  template="${1}.XXXXXX"

  if command -v mktemp >/dev/null 2>&1; then
    tempdir="$(mktemp -d -t "${template}")"
    tempdir_rcode="${?}"
    if [[ "${tempdir_rcode}" == "0" ]]; then
      echo "${tempdir}"
      return 0
    else
      return 1
    fi
  else
    return 20
  fi
}

#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  determine_os
#   DESCRIPTION:  Attempts to determine host os using uname
#    PARAMETERS:  none
#       RETURNS:  0 = OS Detected. Also prints detected os to stdout
#                 1 = Unknown OS
#                 20 = 'uname' not found in path
#-------------------------------------------------------------------------------
determine_os() {
  local uname_out

  if command -v uname >/dev/null 2>&1; then
    uname_out="$(uname)"
    if [[ "${uname_out}" == "" ]]; then
      return 1
    else
      echo "${uname_out}"
      return 0
    fi
  else
    return 20
  fi
}

#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  determine_arch
#   DESCRIPTION:  Attempt to determine architecture of host
#    PARAMETERS:  none
#       RETURNS:  0 = Arch Detected. Also prints detected arch to stdout
#                 1 = Unknown arch
#                 20 = 'uname' not found in path
#-------------------------------------------------------------------------------
determine_arch() {
  local uname_out

  if command -v uname >/dev/null 2>&1; then
    uname_out="$(uname -m)"
    if [[ "${uname_out}" == "" ]]; then
      return 1
    else
      echo "${uname_out}"
      return 0
    fi
  else
    return 20
  fi
}


#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  download_file
#   DESCRIPTION:  Downloads a file into the specified directory.  Attempts to
#                 use curl, then wget.  If neither is found, fail.
#    PARAMETERS:  $1 = url of file to download
#                 $2 = location to download file into on host system
#       RETURNS:  If curl or wget found, returns the return code of curl or wget
#                 20 = Could not find curl and wget
#-------------------------------------------------------------------------------
download_file() {
  local url
  local dir
  local filename
  local rcode

  url="${1}"
  dir="${2}"
  filename="${3}"

  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "${url}" -o "${dir}/${filename}"
    rcode="${?}"
  elif command -v wget >/dev/null 2>&1; then
    wget --quiet  "${url}" -O "${dir}/${filename}"
    rcode="${?}"
  else
    rcode="20"
  fi
  
  return "${rcode}"
}

#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  checksum_check
#   DESCRIPTION:  Attempt to verify checksum of downloaded file to ensure
#                 integrity.  Tries multiple tools before failing.
#    PARAMETERS:  $1 = path to checksum file
#                 $2 = location of file to check
#                 $3 = working directory
#       RETURNS:  0 = checksum verified
#                 1 = checksum verification failed
#                 20 = failed to determine tool to use to check checksum
#                 30 = failed to change into tmp dir
#                 31 = failed to change back into working dir
#-------------------------------------------------------------------------------
checksum_check() {
  local checksum_file
  local file
  local dir
  local rcode
  local shasum_1
  local shasum_2
  local shasum_c

  checksum_file="${1}"
  file="${2}"
  dir="${3}"

  cd "${dir}" || return 30
  ## Only the line of this file: not every tool can skip missing files. The whole name counts, because
  ## that of linux-arm is the start of that of linux-arm64.
  awk -v name="$(basename "${file}")" '$2 == name || $2 == "*" name' "${checksum_file}" > filtered_checksum.txt
  if command -v sha256sum >/dev/null 2>&1; then
    shasum_c="$(sha256sum -c "filtered_checksum.txt")"
    rcode="${?}"
  elif command -v shasum >/dev/null 2>&1; then
    shasum_c="$(shasum -a 256 -c "filtered_checksum.txt")"
    rcode="${?}"
  elif command -v sha256 >/dev/null 2>&1; then
    ## sha256 -c option seems to fail on FreeBSD, so fall back to an if statement
    shasum_1="$(sha256 -q "${file}")"
    shasum_2="$(awk '{print $1}' filtered_checksum.txt)"
    if [[ "${shasum_1}" == "${shasum_2}" ]]; then
      rcode="0"
    else
      rcode="1"
    fi
    shasum_c="Expected: ${shasum_1}, Got: ${shasum_2}"
  else
    return 20
  fi
  cd - >/dev/null 2>&1 || return 31
  
  if [[ "${rcode}" -gt "0" ]]; then
    echo "${shasum_c}"
  fi
  return "${rcode}"
}

#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  create_prefix
#   DESCRIPTION:  Creates the install prefix (and any parent directories). If
#                 EUID not 0, then attempt to use sudo.
#    PARAMETERS:  $1 = prefix
#       RETURNS:  Return code of the tool used to make the directory
#                 0 = Created the directory
#                 >0 = Failed to create directory  
#                 20 = Could not find mkdir command
#                 21 = Could not find sudo command
#-------------------------------------------------------------------------------
create_prefix() {
  local prefix
  local rcode

  prefix="${1}"

  if command -v mkdir >/dev/null 2>&1; then
    if [[ "${EUID}" == "0" ]]; then
      mkdir -p "${prefix}"
      rcode="${?}"
    else
      # first try to create the directory
      mkdir -p "${prefix}" >/dev/null 2>&1
      rcode="${?}"
      if [[ "${rcode}" -gt "0" ]]; then
        # if that fails, try to use sudo
        if command -v sudo >/dev/null 2>&1; then
          print_message "[+] Asking for sudo password to create directory: ${prefix}" "warn"
          sudo mkdir -p "${prefix}"
          rcode="${?}"
        else
          rcode="21"
        fi
      fi
    fi
  else
    rcode="20"
  fi

  return "${rcode}"
}

#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  install_file_linux
#   DESCRIPTION:  Installs a file into a location using 'install'.  If EUID not
#                 0, then attempt to use sudo.
#    PARAMETERS:  $1 = file to install
#                 $2 = location to install file into
#       RETURNS:  0 = File Installed
#                 1 = File not installed
#                 20 = Could not find install command
#                 21 = Could not find sudo command
#-------------------------------------------------------------------------------
install_file_linux() {
  local file
  local prefix
  local rcode

  file="${1}"
  prefix="${2}"

  if command -v install >/dev/null 2>&1; then
    if [[ "${EUID}" == "0" ]]; then
      install -C -b -S '_old' -m 755 -t "${prefix}" "${file}"
      rcode="${?}"
    else
      # First try to install the file
      install -C -b -S '_old' -m 755 -t "${prefix}" "${file}" >/dev/null 2>&1
      rcode="${?}"
      if [[ "${rcode}" -gt "0" ]]; then
        # If that fails, try to use sudo
        if command -v sudo >/dev/null 2>&1; then
          print_message "[+] Asking for sudo password to install file: ${file} to directory: ${prefix}" "warn"
          sudo install -C -b -S '_old' -m 755 -t "${prefix}" "${file}"
          rcode="${?}"
        else
          rcode="21"
        fi
      fi
    fi
  else
    rcode="20"
  fi

  return "${rcode}"
}

#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  install_file_freebsd
#   DESCRIPTION:  Installs a file into a location using 'install'.  If EUID not
#                 0, then attempt to use sudo.
#    PARAMETERS:  $1 = file to install
#                 $2 = location to install file into
#       RETURNS:  0 = File Installed
#                 1 = File not installed
#                 20 = Could not find install command
#                 21 = Could not find sudo command
#-------------------------------------------------------------------------------
install_file_freebsd() {
  local file
  local prefix
  local rcode

  file="${1}"
  prefix="${2}"

  if command -v install >/dev/null 2>&1; then
    if [[ "${EUID}" == "0" ]]; then
      install -C -b -B '_old' -m 755 "${file}" "${prefix}"
      rcode="${?}"
    else
      install -C -b -B '_old' -m 755 "${file}" "${prefix}" >/dev/null 2>&1
      rcode="${?}"
      if [[ "${rcode}" -gt "0" ]]; then
        if command -v sudo >/dev/null 2>&1; then
          print_message "[+] Asking for sudo password to install file: ${file} to directory: ${prefix}" "warn"
          sudo install -C -b -B '_old' -m 755 "${file}" "${prefix}"
          rcode="${?}"
        else
          rcode="21"
        fi
      fi
    fi
  else
    rcode="20"
  fi

  return "${rcode}"
}

# Adds bash completion to the end of a .bashrc file
add_completions_to() {
  cat >> "$1" <<'EOF'

# enable bash completion in interactive shells
if ! shopt -oq posix; then
  if [ -f /usr/share/bash-completion/bash_completion ]; then
    . /usr/share/bash-completion/bash_completion
  elif [ -f /etc/bash_completion ]; then
    . /etc/bash_completion
  fi
fi
EOF
}

#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  install_completions
#   DESCRIPTION:  Installs completion files for bash and zsh
#    PARAMETERS:  none; must be called after install
#       RETURNS:  0 = All good
#                 1 = Something went wrong
#-------------------------------------------------------------------------------
install_completions() {
  case "$SHELL" in
    */zsh)
      mkdir -p "${XDG_CONFIG_HOME:-$HOME/.config}/zsh/completions"
      lanista completion zsh > "${XDG_CONFIG_HOME:-$HOME/.config}/zsh/completions/_lanista"
      print_message "[+] Installed zsh completion file" "ok"
      # shellcheck disable=SC2154 # fpath is set by zsh
      if [[ ! "$fpath" == *"${XDG_CONFIG_HOME:-$HOME/.config}/zsh/completions"* ]]; then
        print_message "[+] To enable, add the following to your .zshrc:" "info"
        echo
        print_message "fpath+=\"${XDG_CONFIG_HOME:-$HOME/.config}/zsh/completions\"" "info"
        print_message "autoload -U compinit && compinit" "info"
        echo
      fi
      ;;

    */bash)
      if [[ "$EUID" -eq 0 ]]; then
        completionsdir=$(pkg-config --variable=completionsdir bash-completion 2>/dev/null || echo "/usr/share/bash-completion/completions")
        mkdir -p "$completionsdir"
        lanista completion bash > "$completionsdir/lanista"
        print_message "[+] Installed bash completion file for all users in $completionsdir" "ok"
      else
        user_completions_dir="${BASH_COMPLETION_USER_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/bash-completion}/completions"
        mkdir -p "$user_completions_dir"
        lanista completion bash > "$user_completions_dir/lanista"
        print_message "[+] Installed bash completion file in $user_completions_dir" "ok"
        print_message "[+] To enable, add the following to your .bashrc:" "info"
        echo
        print_message "source \"$user_completions_dir/lanista\"" "info"
        echo
      fi
      ;;

    *)
      print_message "[+] Unsupported shell: $SHELL" "error"
      return 1
      ;;
  esac

  # If the shell is bash, check the user's .bashrc file to make sure completions are enabled
  if [[ "$SHELL" == "/bin/bash" ]]; then
    if [[ ! -f "${HOME}/.bashrc" ]]; then
      print_message "[+] .bashrc file not found. Skipping completions check." "info"
    else
      # Add the completions script to the .bashrc file if it's not already there
      if [[ "${EUID}" == "0" ]] && { ! grep -q 'enable bash completion in interactive shells' "${HOME}/.bashrc" && ! grep -q 'enable programmable completion features' "${HOME}/.bashrc"; }; then 
        add_completions_to "${HOME}/.bashrc"
        print_message "[+] Installed bash completion commands to .bashrc" "info"
        print_message "[+] Bash completions will be enabled when you spawn a new shell" "info"
      else
        print_message "[+] Bash completion commands already in .bashrc" "info"
      fi
    fi
  fi
  return 0
}


# Quitting the server installer at its questions leaves the files it unpacked. True when the folder has
# nothing else in it: no settings, database, log or finished step, and no service.
only_unpacked() {
  local dir="$1" unit="$2"
  [[ "${dir}" == */opt/lanista ]] && [[ -f "${dir}/lanista-server" ]] &&
    [[ ! -f "${unit}.service" ]] && [[ ! -f "${unit}-install.service" ]] &&
    [[ -z "$(find "${dir}" -mindepth 1 -maxdepth 1 ! -name ansible ! -name packer ! -name install ! -name previous-versions ! -name lanista-server 2>&1)" ]] &&
    [[ -z "$(ls -A "${dir}/install" 2>&1)" ]]
}

#---  FUNCTION  ----------------------------------------------------------------
#          NAME:  main
#   DESCRIPTION:  Does everything
#    PARAMETERS:  1 = prefix
#       RETURNS:  0 = All good
#                 1 = Something went wrong
#-------------------------------------------------------------------------------
main() {
  local prefix
  local tmpdir
  local tmpdir_rcode
  local lanista_arch
  local lanista_arch_rcode
  local lanista_os
  local lanista_os_rcode
  local lanista_base_url
  local lanista_url
  local lanista_file
  local lanista_checksum_file
  local lanista_bin_name
  local lanista_checksum_url
  local server_dir
  local server_unit
  local download_file_rcode
  local download_checksum_file_rcode
  local checksum_check_rcode
  local install_file_rcode
  local create_prefix_rcode

  if ! command_exists grep; then
    echo "Error: 'grep' not found in path. Please install it."
    exit 1
  fi

  if [[ -n "${LANISTA_VERSION}" ]]; then
    LATEST_TAG="${LANISTA_VERSION}"
  elif command_exists curl; then
    LATEST_TAG=$(curl -fsSL "${LANISTA_API_BASE}/repos/${LANISTA_REPO}/releases?per_page=30" | grep -o '"tag_name": *"[^"]*' | sed 's/.*"//' | grep -v -e '-beta' -e '-rc' | head -n1)
  elif command_exists wget; then
    LATEST_TAG=$(wget -qO- "${LANISTA_API_BASE}/repos/${LANISTA_REPO}/releases?per_page=30" | grep -o '"tag_name": *"[^"]*' | sed 's/.*"//' | grep -v -e '-beta' -e '-rc' | head -n1)
  else
      echo "Error: Neither curl nor wget is available. Please install one of them."
      exit 1
  fi
  if [[ -z "${LATEST_TAG}" ]]; then
    echo "Error: could not find a release of ${LANISTA_REPO}. Is the repository public and does it have releases? Set LANISTA_VERSION to pick a tag."
    exit 1
  fi

  lanista_bin_name="lanista-client"
  lanista_base_url="${LANISTA_DOWNLOAD_BASE}/${LANISTA_REPO}/releases/download/${LATEST_TAG}"
  prefix="${1}"

  print_banner
  print_message "[+] Client install prefix set to ${prefix}" "info"
  
  tmpdir="$(make_tempdir "${lanista_bin_name}")"
  tmpdir_rcode="${?}"
  if [[ "${tmpdir_rcode}" == "0" ]]; then
    print_message "[+] Created temp dir at ${tmpdir}" "info"
  elif [[ "${tmpdir_rcode}" == "1" ]]; then
    print_message "[+] Failed to create temp dir at ${tmpdir}" "error"
  else
    print_message "[+] 'mktemp' not found in path. Is it installed?" "error"
    exit 1
  fi

  lanista_arch="$(determine_arch)"
  lanista_arch_rcode="${?}"
  if [[ "${lanista_arch_rcode}" == "0" ]]; then
    print_message "[+] Architecture detected as ${lanista_arch}" "info"
  elif [[ "${lanista_arch_rcode}" == "1" ]]; then
    print_message "[+] Architecture not detected" "error"
    exit 1
  else
    print_message "[+] 'uname' not found in path. Is it installed?" "error"
    exit 1
  fi

  lanista_os="$(determine_os)"
  lanista_os_rcode="${?}"
  if [[ "${lanista_os_rcode}" == "0" ]]; then
    print_message "[+] OS detected as ${lanista_os}" "info"
  elif [[ "${lanista_os_rcode}" == "1" ]]; then
    print_message "[+] OS not detected" "error"
    exit 1
  else
    print_message "[+] 'uname' not found in path. Is it installed?" "error"
    exit 1
  fi

  case "${lanista_os}" in
     "Darwin" ) lanista_os="macOS";;
     "Linux" ) lanista_os="linux";;
    *"BusyBox"* )
        lanista_os="linux"
        ;;
    "CYGWIN"* ) lanista_os="windows";
                print_message "[+] Cygwin is currently unsupported." "error";
                exit 1;;
  esac

  case "${lanista_arch}" in
     "x86_64" ) lanista_arch="amd64";;
      "amd64" ) lanista_arch="amd64";;
    "aarch64" ) lanista_arch="arm64";;
      "arm64" ) lanista_arch="arm64";;
     "armv7l" ) lanista_arch="arm";;
     "armv8l" ) lanista_arch="arm";;
     "armv9l" ) lanista_arch="arm";;
       "i686" ) lanista_arch="386";;
            * ) lanista_arch="unknown";;
  esac

  lanista_file="${lanista_bin_name}_${lanista_os}-${lanista_arch}"
  lanista_checksum_file="lanista_${LATEST_TAG}_checksums.txt"
  lanista_url="${lanista_base_url}/${lanista_file}"
  lanista_checksum_url="${lanista_base_url}/${lanista_checksum_file}"
  download_file "${lanista_url}" "${tmpdir}" "${lanista_file}"
  download_file_rcode="${?}"
  if [[ "${download_file_rcode}" == "0" ]]; then
    print_message "[+] Downloaded ${lanista_file} into ${tmpdir}" "info"
  elif [[ "${download_file_rcode}" == "1" ]]; then
    print_message "[+] Failed to download ${lanista_file}" "error"
    exit 1
  elif [[ "${download_file_rcode}" == "20" ]]; then
    print_message "[+] Failed to locate curl or wget" "error"
    exit 1
  else
    print_message "[+] Return code of download tool returned an unexpected value of ${download_file_rcode}" "error"
    exit 1
  fi
  download_file "${lanista_checksum_url}" "${tmpdir}" "${lanista_checksum_file}"
  download_checksum_file_rcode="${?}"
  if [[ "${download_checksum_file_rcode}" == "0" ]]; then
    print_message "[+] Downloaded checksums file into ${tmpdir}" "info"
  elif [[ "${download_checksum_file_rcode}" == "1" ]]; then
    print_message "[+] Failed to download checksums" "error"
    exit 1
  elif [[ "${download_checksum_file_rcode}" == "20" ]]; then
    print_message "[+] Failed to locate curl or wget" "error"
    exit 1
  else
    print_message "[+] Return code of download tool returned an unexpected value of ${download_checksum_file_rcode}" "error"
    exit 1
  fi

  checksum_check "${tmpdir}/${lanista_checksum_file}" "${tmpdir}/${lanista_file}" "${tmpdir}"
  checksum_check_rcode="${?}"
  if [[ "${checksum_check_rcode}" == "0" ]]; then
    print_message "[+] Checksum of ${tmpdir}/${lanista_file} verified" "ok"
  elif [[ "${checksum_check_rcode}" == "1" ]]; then
    print_message "[+] Failed to verify checksum of ${tmpdir}/${lanista_file}" "error"
    exit 1
  elif [[ "${checksum_check_rcode}" == "20" ]]; then
    print_message "[+] Failed to find tool to verify sha256 sums" "error"
    exit 1
  elif [[ "${checksum_check_rcode}" == "30" ]]; then
    print_message "[+] Failed to change into working directory ${tmpdir}" "error"
    exit 1
  elif [[ "${checksum_check_rcode}" == "31" ]]; then
    print_message "[+] Failed to change back into working directory. Are you running this in a directory you have no access to?" "error"
    exit 1
  else
    print_message "[+] Unknown return code returned while checking checksum of ${tmpdir}/${lanista_file}. Returned ${checksum_check_rcode}" "error"
    exit 1
  fi

  if [[ ! -d "${prefix}" ]]; then
    create_prefix "${prefix}"
    create_prefix_rcode="${?}"
    if [[ "${create_prefix_rcode}" == "0" ]]; then
      print_message "[+] Created install prefix at ${prefix}" "info"
    elif [[ "${create_prefix_rcode}" == "20" ]]; then
      print_message "[+] Failed to find mkdir in path" "error"
      exit 1
    elif [[ "${create_prefix_rcode}" == "21" ]]; then
      print_message "[+] Failed to find sudo in path" "error"
      exit 1
    else
      print_message "[+] Failed to create the install prefix: ${prefix}" "error"
      exit 1
    fi
  else
    print_message "[+] Install prefix already exists. No need to create it." "info"
  fi

  # Rename the client to just 'lanista'
  mv "${tmpdir}/${lanista_bin_name}_${lanista_os}-${lanista_arch}" "${tmpdir}/lanista"
  case "${lanista_os}" in
    "linux" ) install_file_linux "${tmpdir}/lanista" "${prefix}/";
              install_file_rcode="${?}";;
    "macOS" ) xattr -d com.apple.quarantine "${tmpdir}/lanista" 2>/dev/null;
              install_file_freebsd "${tmpdir}/lanista" "${prefix}/";
              install_file_rcode="${?}";;
  esac

  if [[ "${install_file_rcode}" == "0" ]] ; then
    print_message "[+] Installed ${lanista_file} to ${prefix}/ as 'lanista'" "ok"
  elif [[ "${install_file_rcode}" == "1" ]]; then
    print_message "[+] Failed to install ${lanista_file} as 'lanista'" "error"
    exit 1
  elif [[ "${install_file_rcode}" == "20" ]]; then
    print_message "[+] Failed to locate 'install' command" "error"
    exit 1
  elif [[ "${install_file_rcode}" == "21" ]]; then
    print_message "[+] Failed to locate 'sudo' command" "error"
    exit 1
  else
    print_message "[+] Install attempt returned an unexpected value of ${install_file_rcode}" "error"
    exit 1
  fi

  print_message "[+] Lanista client installation complete" "ok"

  if [[ "${LANISTA_NONINTERACTIVE:-0}" == "1" ]]; then
    print_message "[+] LANISTA_NONINTERACTIVE=1: skipping completions and server install/update" "info"
    return 0
  fi

  # Completions
  if { [[ "$SHELL" == "/bin/zsh" ]] && [[ ! -f "${XDG_CONFIG_HOME:-$HOME/.config}/zsh/completions/_lanista" ]]; } || \
    { [[ "$SHELL" == "/bin/bash" ]] && \
      { [[ "${EUID}" == "0" ]] && { { command_exists pkg-config && [[ ! -f "$(pkg-config --variable=completionsdir bash-completion)/lanista" ]]; } || { ! command_exists pkg-config && [[ ! -f "/usr/share/bash-completion/completions/lanista" ]]; }; } } || \
      { [[ "${EUID}" != "0" ]] && [[ ! -f "${XDG_DATA_HOME:-$HOME/.local/share}/bash-completion/completions/lanista" ]]; }; }; then

    print_message "[?] Would you like to install shell completions so tab works with the 'lanista' command?" "warn"
    
    if [[ "$SHELL" == "/bin/zsh" ]]; then
      print_message "[?] (y/n): " "warn"
      read -r completions_response </dev/tty
    else
      read -r -p "[?] (y/n): " completions_response </dev/tty
    fi
    
    case "${completions_response}" in
      y|Y ) 
        print_message "[+] Installing Lanista completions" "info"
        install_completions
        ;;
      n|N ) 
        print_message "[+] Skipping Lanista completions installation" "info"
        ;;
      * ) 
        print_message "[-_-] Invalid response. Skipping Lanista completions installation" "error"
        ;;
    esac
  else
    print_message "[+] Shell completions already installed" "info"
  fi
  
  server_dir="${LANISTA_SERVER_ROOT}/opt/lanista"
  server_unit="${LANISTA_SERVER_ROOT}/etc/systemd/system/lanista"

  if [[ "${lanista_os}" == "linux" ]] && [[ "${lanista_arch}" == "amd64" ]] && { [[ ! -d "${server_dir}" ]] || only_unpacked "${server_dir}" "${server_unit}"; }; then
    # Check if this is a Debian 12 or 13 host by reading /etc/debian_version
    if [[ -f "${LANISTA_SERVER_ROOT}/etc/os-release" ]]; then
      # shellcheck source=/dev/null
      source "${LANISTA_SERVER_ROOT}/etc/os-release"
      if [[ "${ID}" == "debian" ]] && { [[ "${VERSION_ID}" == "12" ]] || [[ "${VERSION_ID}" == "13" ]]; }; then
        print_message "[?] Would you like to install the Lanista server on this host?" "warn"
        if [[ "$SHELL" == "/bin/zsh" ]]; then
          print_message "[?] (y/n): " "warn"
          read -r install_server </dev/tty
        else
          read -r -p "[?] (y/n): " install_server </dev/tty
        fi
        case "${install_server}" in
          "y" ) print_message "[+] Installing Lanista server" "info"
                if [[ -f /usr/bin/pveversion ]] && [[ -z ${LANGUAGE+x} ]]; then
                  print_message "[+] Detected Proxmox host with unset LANGUAGE env var. Setting locale to en_US.UTF-8" "info"
                  export LANGUAGE=en_US.UTF-8
                  export LC_ALL=en_US.UTF-8
                  export LANG=en_US.UTF-8
                  export LC_CTYPE=en_US.UTF-8
                fi
                # Download
                download_file "${lanista_base_url}/lanista-server" "${tmpdir}" "lanista-server"
                download_file_rcode="${?}"
                if [[ "${download_file_rcode}" == "0" ]]; then
                  print_message "[+] Downloaded lanista-server into ${tmpdir}" "info"
                elif [[ "${download_file_rcode}" == "1" ]]; then
                  print_message "[+] Failed to download lanista-server" "error"
                  exit 1
                elif [[ "${download_file_rcode}" == "20" ]]; then
                  print_message "[+] Failed to locate curl or wget" "error"
                  exit 1
                else
                  print_message "[+] Return code of download tool returned an unexpected value of ${download_file_rcode}" "error"
                  exit 1
                fi
                # Checksum check
                checksum_check "${tmpdir}/${lanista_checksum_file}" "${tmpdir}/lanista-server" "${tmpdir}"
                checksum_check_rcode="${?}"
                if [[ "${checksum_check_rcode}" == "0" ]]; then
                  print_message "[+] Checksum of ${tmpdir}/lanista-server verified" "ok"
                elif [[ "${checksum_check_rcode}" == "1" ]]; then
                  print_message "[+] Failed to verify checksum of ${tmpdir}/lanista-server" "error"
                  exit 1
                elif [[ "${checksum_check_rcode}" == "20" ]]; then
                  print_message "[+] Failed to find tool to verify sha256 sums" "error"
                  exit 1
                elif [[ "${checksum_check_rcode}" == "30" ]]; then
                  print_message "[+] Failed to change into working directory ${tmpdir}" "error"
                  exit 1
                elif [[ "${checksum_check_rcode}" == "31" ]]; then
                  print_message "[+] Failed to change back into working directory. Are you running this in a directory you have no access to?" "error"
                  exit 1
                else
                  print_message "[+] Unknown return code returned while checking checksum of ${tmpdir}/lanista-server. Returned ${checksum_check_rcode}" "error"
                  exit 1
                fi
                # Chmod
                chmod +x "${tmpdir}/lanista-server"
                # Install
                if [[ -d "${server_dir}" ]]; then
                  print_message "[+] Removing the files of an install that was cancelled before it started" "info"
                  rm -rf "${server_dir:?}"
                fi
                if [[ "${EUID}" == "0" ]]; then
                  "${tmpdir}/lanista-server"
                else
                  if command -v sudo >/dev/null 2>&1; then
                    sudo --preserve-env=http_proxy,https_proxy,HTTP_PROXY,HTTPS_PROXY "${tmpdir}/lanista-server"
                  else
                    print_message "[+] Failed to locate 'sudo' command" "error"
                    exit 1
                  fi
                fi
                ;;
          "n" ) print_message "[+] Skipping Lanista server installation" "info"
                ;;
            * ) print_message "[-_-] Invalid response. Skipping Lanista server installation" "error"
                ;;
        esac
        fi
      fi # End of /etc/os-release check
  elif [[ "${lanista_os}" == "linux" ]] && [[ "${lanista_arch}" == "amd64" ]] && [[ -d "${server_dir}" ]]; then
    if [[ ! -f "${server_unit}.service" ]] && [[ ! -f "${server_unit}-install.service" ]]; then
      print_message "[!] The ${server_dir} directory exists but Lanista is not installed and is not currently installing" "error"
      print_message "[!] Remove the ${server_dir} directory and re-run this script if you wish to install" "error"
      exit 1
    elif [[ ! -f "${server_unit}.service" ]] && [[ -f "${server_unit}-install.service" ]]; then
      print_message "[!] Lanista is currently installing!" "error"
      exit 1    
    else
      print_message "[+] Lanista server already installed in ${server_dir}" "info"
      print_message "[?] Would you like to update the Lanista server on this host?" "warn"
      if [[ "$SHELL" == "/bin/zsh" ]]; then
        print_message "[?] (y/n): " "warn"
        read -r update_server </dev/tty
      else
        read -r -p "[?] (y/n): " update_server </dev/tty
      fi
      case "${update_server}" in
        "y" ) print_message "[+] Updating Lanista server" "info"
              # Download
              download_file "${lanista_base_url}/lanista-server" "${tmpdir}" "lanista-server"
              download_file_rcode="${?}"
              if [[ "${download_file_rcode}" == "0" ]]; then
                print_message "[+] Downloaded lanista-server into ${tmpdir}" "info"
              elif [[ "${download_file_rcode}" == "1" ]]; then
                print_message "[+] Failed to download lanista-server" "error"
                exit 1
              elif [[ "${download_file_rcode}" == "20" ]]; then
                print_message "[+] Failed to locate curl or wget" "error"
                exit 1
              else
                print_message "[+] Return code of download tool returned an unexpected value of ${download_file_rcode}" "error"
                exit 1
              fi
              # Checksum check
              checksum_check "${tmpdir}/${lanista_checksum_file}" "${tmpdir}/lanista-server" "${tmpdir}"
              checksum_check_rcode="${?}"
              if [[ "${checksum_check_rcode}" == "0" ]]; then
                print_message "[+] Checksum of ${tmpdir}/lanista-server verified" "ok"
              elif [[ "${checksum_check_rcode}" == "1" ]]; then
                print_message "[+] Failed to verify checksum of ${tmpdir}/lanista-server" "error"
                exit 1
              elif [[ "${checksum_check_rcode}" == "20" ]]; then
                print_message "[+] Failed to find tool to verify sha256 sums" "error"
                exit 1
              elif [[ "${checksum_check_rcode}" == "30" ]]; then
                print_message "[+] Failed to change into working directory ${tmpdir}" "error"
                exit 1
              elif [[ "${checksum_check_rcode}" == "31" ]]; then
                print_message "[+] Failed to change back into working directory. Are you running this in a directory you have no access to?" "error"
                exit 1
              else
                print_message "[+] Unknown return code returned while checking checksum of ${tmpdir}/lanista-server. Returned ${checksum_check_rcode}" "error"
                exit 1
              fi
              # Chmod
              chmod +x "${tmpdir}/lanista-server"
              # Update
              if [[ "${EUID}" == "0" ]]; then
                "${tmpdir}/lanista-server" --update
              else
                if command -v sudo >/dev/null 2>&1; then
                  sudo "${tmpdir}/lanista-server" --update
                else
                  print_message "[+] Failed to locate 'sudo' command" "error"
                  exit 1
                fi
              fi
              ;;
        "n" ) print_message "[+] Skipping Lanista server update" "info"
              ;;
          * ) print_message "[-_-] Invalid response. Skipping Lanista server update" "error"
              ;;
      esac
    fi # Lanista service check
  fi

  exit 0
}

#-------------------------------------------------------------------------------
#  ARGUMENT PARSING
#-------------------------------------------------------------------------------
OPTS="hp:"
while getopts "${OPTS}" optchar; do
  case "${optchar}" in
    'h' ) print_help
          exit 0
          ;;
    'p' ) INSTALL_PREFIX="${OPTARG}"
          ;;
     /? ) print_message "Unknown option ${OPTARG}" "warn"
          ;;
  esac
done

#-------------------------------------------------------------------------------
# CALL MAIN
#-------------------------------------------------------------------------------
main "${INSTALL_PREFIX}"