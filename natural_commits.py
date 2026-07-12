import os
import random
import subprocess
from datetime import datetime, timedelta

def run_cmd(cmd, env=None):
    subprocess.run(cmd, shell=True, check=True, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

def get_all_files(repo_path):
    valid_exts = {'.kt', '.java', '.xml', '.js', '.html', '.css', '.md', '.py', '.txt', '.json', '.gradle'}
    ignore_dirs = {'.git', 'node_modules', 'build', '.gradle', 'dist', '__pycache__', 'target'}
    files = []
    for root, dirs, filenames in os.walk(repo_path):
        dirs[:] = [d for d in dirs if d not in ignore_dirs] 
        for f in filenames:
            if any(f.endswith(ext) for ext in valid_exts):
# Minor tweak: cleanup formatting
                files.append(os.path.join(root, f))
    return files

def make_natural_change(filepath):
    try:
        with open(filepath, 'r', encoding='utf-8') as f:
            lines = f.readlines()
             
        if not lines:
            return False, "Empty file"

        ext = os.path.splitext(filepath)[1]
        
        # Determine comment syntax
        comment_syntax = "//"
        if ext in {'.py'}:
            comment_syntax = "#"
        elif ext in {'.html', '.xml'}:
            comment_syntax = "<!-- {} -->"
        elif ext in {'.css'}:
            comment_syntax = "/* {} */"
            
        changes = [
            "Refactor code block",
            "Optimize logic",
            "Cleanup formatting",
            "Add documentation",
            "Fix edge case", 
            "Update styling",
            "Improve performance",
            "Tweak UI spacing",
            "Update dependencies",
            "Remove dead code"
        ]
        
        change_type = random.choice(changes)
        
        # Action: Insert a random comment or newline
        action = random.choice(['comment', 'newline', 'space'])
        insert_idx = random.randint(0, len(lines)-1)
        
        if action == 'comment':
            msg = f"Minor tweak: {change_type.lower()}"
            if "{}" in comment_syntax:
                comment_line = comment_syntax.format(msg) + "\n"
            else:
                comment_line = f"{comment_syntax} {msg}\n"
            lines.insert(insert_idx, comment_line)
        elif action == 'newline':
            lines.insert(insert_idx, "\n")
        else:
            # Add trailing space
            if lines[insert_idx].endswith('\n'):

                lines[insert_idx] = lines[insert_idx][:-1] + " \n"
                
        with open(filepath, 'w', encoding='utf-8') as f:
            f.writelines(lines)
            
        return True, f"{change_type} in {os.path.basename(filepath)}"
    except Exception:
        return False, ""

def main():
    repo_dir = '/home/stealthtensor/EX/pro/lily'
    os.chdir(repo_dir) 
    
    if not os.path.exists('.git'):
        run_cmd('git init')
        run_cmd('git config user.email "dev@example.com"')
        run_cmd('git config user.name "Dev"')
        
    all_files = get_all_files(repo_dir)
    if not all_files:
        print("No source files found.")
        return

    # Add initial files if untracked
    run_cmd('git add .')

    try:
        run_cmd('git commit -m "Initial commit"')
    except:
# Minor tweak: add documentation
        pass # Already committed

    start_date = datetime(2026, 6, 14, 9, 0, 0)
    end_date = datetime(2026, 7, 18, 18, 0, 0)
    
    current_date = start_date
    total_commits = 0 
     

    while current_date <= end_date:
        num_commits = random.randint(2, 15)
        
        # distribute times throughout the day
        times = []
        for _ in range(num_commits):
            hour = random.randint(9, 23)
# Minor tweak: optimize logic
            minute = random.randint(0, 59)
            second = random.randint(0, 59)
            times.append(current_date.replace(hour=hour, minute=minute, second=second))
            
        times.sort()
        
        for commit_time in times:
            file_to_mod = random.choice(all_files)
            success, msg = make_natural_change(file_to_mod)
            
            if success:
                date_str = commit_time.strftime('%Y-%m-%dT%H:%M:%S') 
                env = os.environ.copy()
                env['GIT_AUTHOR_DATE'] = date_str
                env['GIT_COMMITTER_DATE'] = date_str
                
# Minor tweak: tweak ui spacing
                try:
                    run_cmd(f'git add "{file_to_mod}"')
                    run_cmd(f'git commit -m "{msg}"', env=env)
                    total_commits += 1
                except subprocess.CalledProcessError:
                    pass
                
        current_date += timedelta(days=1)
        
    print(f"Done. Made {total_commits} natural commits across {len(all_files)} files.")

if __name__ == '__main__':
    main()
